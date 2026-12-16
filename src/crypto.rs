//! Column encryption for the message store. The key is protected with Windows DPAPI,
//! so only the same Windows user can unwrap it.

use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};
use chacha20poly1305::{
    KeyInit, XChaCha20Poly1305, XNonce,
    aead::{Aead, Payload},
};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::Cryptography::{CRYPT_INTEGER_BLOB, CryptProtectData, CryptUnprotectData},
};

const NONCE_LEN: usize = 24;

pub struct Cipher(XChaCha20Poly1305);

impl Cipher {
    pub fn new(key: &[u8; 32]) -> Self {
        Self(XChaCha20Poly1305::new(key.into()))
    }

    /// Loads the key file, creating it on first run.
    pub fn open(path: &Path) -> Result<Self> {
        let key = if path.exists() {
            dpapi(&std::fs::read(path)?, false)?
        } else {
            let key: [u8; 32] = rand::random();
            std::fs::write(path, dpapi(&key, true)?)?;
            key.to_vec()
        };
        let key: [u8; 32] = key.try_into().map_err(|_| anyhow!("invalid key file"))?;
        Ok(Self::new(&key))
    }

    /// `context` binds the ciphertext to its column so values cannot be swapped around.
    pub fn seal(&self, context: &str, text: &str) -> Result<Vec<u8>> {
        self.seal_bytes(context, text.as_bytes())
    }

    pub fn seal_bytes(&self, context: &str, data: &[u8]) -> Result<Vec<u8>> {
        let nonce: [u8; NONCE_LEN] = rand::random();
        let payload = Payload {
            msg: data,
            aad: context.as_bytes(),
        };
        let sealed = self
            .0
            .encrypt(XNonce::from_slice(&nonce), payload)
            .map_err(|_| anyhow!("encryption failed"))?;
        Ok([nonce.as_slice(), &sealed].concat())
    }

    pub fn open_text(&self, context: &str, data: &[u8]) -> Result<String> {
        String::from_utf8(self.open_bytes(context, data)?).context("decrypted value is not UTF-8")
    }

    pub fn open_bytes(&self, context: &str, data: &[u8]) -> Result<Vec<u8>> {
        if data.len() < NONCE_LEN {
            bail!("encrypted value too short");
        }
        let (nonce, sealed) = data.split_at(NONCE_LEN);
        let payload = Payload {
            msg: sealed,
            aad: context.as_bytes(),
        };
        self.0
            .decrypt(XNonce::from_slice(nonce), payload)
            .map_err(|_| anyhow!("decryption failed"))
    }
}

fn dpapi(data: &[u8], protect: bool) -> Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(data.len())?,
        pbData: data.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    // SAFETY: `input` points at `data` for the duration of the call, all optional pointers
    // are null, and `output` is freed with LocalFree after being copied.
    unsafe {
        let ok = if protect {
            CryptProtectData(
                &input,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                0,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                0,
                &mut output,
            )
        };
        if ok == 0 {
            bail!("Windows data protection failed");
        }
        let result = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_context_binding() {
        let cipher = Cipher::new(&[7; 32]);
        let sealed = cipher.seal("body", "merhaba").unwrap();
        assert_eq!(cipher.open_text("body", &sealed).unwrap(), "merhaba");
        assert!(cipher.open_text("name", &sealed).is_err());
    }

    #[test]
    fn dpapi_round_trip() {
        let wrapped = dpapi(b"secret", true).unwrap();
        assert_ne!(wrapped, b"secret");
        assert_eq!(dpapi(&wrapped, false).unwrap(), b"secret");
    }
}
