//! Data locations under `%LOCALAPPDATA%\WhatsRustApp`.

use std::path::PathBuf;

use anyhow::{Context, Result};

pub struct Paths {
    pub settings: PathBuf,
    /// Account keys, written by the protocol library. Not encrypted.
    pub session_db: PathBuf,
    /// Chats and messages; content columns are encrypted.
    pub messages_db: PathBuf,
    /// DPAPI-protected key for `messages_db`.
    pub key: PathBuf,
    /// Downloaded attachments, as plain files so other programs can open them.
    pub media: PathBuf,
}

impl Paths {
    pub fn new() -> Result<Self> {
        let base = std::env::var_os("LOCALAPPDATA").context("LOCALAPPDATA is not set")?;
        let dir = PathBuf::from(base).join("WhatsRustApp");
        // Keep the session and history of installations from before the rename.
        let old = dir.with_file_name("whatsapp-rs-desktop");
        if !dir.exists() && old.exists() {
            std::fs::rename(&old, &dir)
                .context("close the old application, then start this one again")?;
        }
        std::fs::create_dir_all(&dir)?;
        Ok(Self {
            session_db: dir.join("session.db"),
            messages_db: dir.join("messages.db"),
            key: dir.join("messages.key"),
            media: dir.join("media"),
            settings: dir.join("settings.txt"),
        })
    }
}
