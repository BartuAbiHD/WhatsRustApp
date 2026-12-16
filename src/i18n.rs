//! Interface strings. Sources are English; Turkish comes from the table below.

use std::sync::atomic::{AtomicBool, Ordering};

static TURKISH: AtomicBool = AtomicBool::new(false);

pub fn set_turkish(turkish: bool) {
    TURKISH.store(turkish, Ordering::Relaxed);
}

/// The string in the current language. Untranslated strings stay English.
pub fn t(english: &'static str) -> &'static str {
    if !TURKISH.load(Ordering::Relaxed) {
        return english;
    }
    turkish(english).unwrap_or(english)
}

fn turkish(english: &str) -> Option<&'static str> {
    TABLE
        .iter()
        .find(|(source, _)| *source == english)
        .map(|(_, translation)| *translation)
}

#[rustfmt::skip]
const TABLE: &[(&str, &str)] = &[
    ("Cancel", "Vazgeç"),
    ("the file has expired and the phone could not send it again", "dosyanın süresi dolmuş ve telefon yeniden gönderemedi"),
    ("the file has expired on the server", "dosyanın sunucudaki süresi dolmuş"),
    ("the phone no longer has this file", "dosya artık telefonda yok"),
    ("Play", "Oynat"),
    ("Pause", "Duraklat"),
    ("Could not play the recording", "Kayıt oynatılamadı"),
    ("Log out?", "Çıkış yapılsın mı?"),
    ("This unlinks the device and deletes the history and downloaded media.", "Cihazın bağlantısı kaldırılır; geçmiş ve indirilen medya silinir."),
    ("Log out and delete", "Çıkış yap ve sil"),
    ("Send file?", "Dosya gönderilsin mi?"),
    ("Caption", "Açıklama"),
    ("Send", "Gönder"),
    ("Close", "Kapat"),
    ("Save as…", "Farklı kaydet…"),
    ("Forward to", "Şuraya ilet"),
    ("Delete for everyone?", "Herkesten silinsin mi?"),
    ("Delete", "Sil"),
    ("Leave this group?", "Gruptan ayrılınsın mı?"),
    ("Remove this member?", "Üye çıkarılsın mı?"),
    ("Change this member's role?", "Üyenin rolü değiştirilsin mi?"),
    ("Confirm", "Onayla"),
    ("Delete for me?", "Benden silinsin mi?"),
    ("Removes the message from this computer only.", "Mesaj yalnızca bu bilgisayardan silinir."),
    ("New message", "Yeni mesaj"),
    ("typing…", "yazıyor…"),
    ("{name} is typing…", "{name} yazıyor…"),
    ("online", "çevrimiçi"),
    ("last seen {time}", "son görülme {time}"),
    ("Dismiss", "Kapat"),
    ("Info", "Bilgi"),
    ("Select a chat", "Bir sohbet seçin"),
    ("Could not read history", "Geçmiş okunamadı"),
    ("Could not open the file", "Dosya açılamadı"),
    ("Could not save the message", "Mesaj kaydedilemedi"),
    ("the file is larger than 100 MB", "dosya 100 MB'tan büyük"),
    ("Could not read the file", "Dosya okunamadı"),
    ("No image to paste", "Yapıştırılacak görsel yok"),
    ("Could not save the file", "Dosya kaydedilemedi"),
    ("Could not delete", "Silinemedi"),
    ("Could not delete the downloaded file", "İndirilen dosya silinemedi"),
    ("Could not save the setting", "Ayar kaydedilemedi"),
    ("The application could not start", "Uygulama başlatılamadı"),
    ("Chats", "Sohbetler"),
    ("Archived", "Arşivlenmiş"),
    ("Settings", "Ayarlar"),
    ("Offline, reconnecting…", "Çevrimdışı, yeniden bağlanılıyor…"),
    ("Connecting…", "Bağlanılıyor…"),
    ("Search (Ctrl+F)", "Ara (Ctrl+F)"),
    ("← Back to chats", "← Sohbetlere dön"),
    ("Archived ({count})", "Arşivlenmiş ({count})"),
    ("No chats here.", "Burada sohbet yok."),
    ("Messages", "Mesajlar"),
    ("Unpin", "Sabitlemeyi kaldır"),
    ("Pin", "Sabitle"),
    ("Unarchive", "Arşivden çıkar"),
    ("Archive", "Arşivle"),
    ("Unmute", "Sesi aç"),
    ("Mute for 8 hours", "8 saat sessize al"),
    ("Mute for 1 week", "1 hafta sessize al"),
    ("Mute always", "Süresiz sessize al"),
    ("Unread messages: {count}", "Okunmamış mesaj: {count}"),
    ("Replying to: {text}", "Yanıtlanıyor: {text}"),
    ("Editing message", "Mesaj düzenleniyor"),
    ("Cancel reply or edit", "Yanıtı veya düzenlemeyi iptal et"),
    ("Emoji", "Emoji"),
    ("Attach", "Ekle"),
    ("File…", "Dosya…"),
    ("Image from clipboard", "Panodaki görsel"),
    ("Type a message", "Bir mesaj yazın"),
    ("This message was deleted", "Bu mesaj silindi"),
    ("edited", "düzenlendi"),
    ("not sent", "gönderilemedi"),
    ("sending", "gönderiliyor"),
    ("downloading…", "indiriliyor…"),
    ("failed, click to retry", "başarısız, yeniden denemek için tıklayın"),
    ("click to open", "açmak için tıklayın"),
    ("click to save", "kaydetmek için tıklayın"),
    ("loading…", "yükleniyor…"),
    ("click to download", "indirmek için tıklayın"),
    ("Remove my reaction", "Tepkimi kaldır"),
    ("Reply", "Yanıtla"),
    ("Forward…", "İlet…"),
    ("Copy text", "Metni kopyala"),
    ("Edit", "Düzenle"),
    ("Delete for everyone", "Herkesten sil"),
    ("Delete for me", "Benden sil"),
    ("Group info", "Grup bilgisi"),
    ("New name", "Yeni ad"),
    ("Rename", "Adını değiştir"),
    ("Phone with country code", "Ülke kodlu telefon"),
    ("Add", "Ekle"),
    ("Leave group…", "Gruptan ayrıl…"),
    ("{count} members", "{count} üye"),
    ("admin", "yönetici"),
    ("Right-click to manage", "Yönetmek için sağ tıklayın"),
    ("Dismiss as admin", "Yöneticiliğini al"),
    ("Make admin", "Yönetici yap"),
    ("Remove from group", "Gruptan çıkar"),
    ("Link this computer", "Bu bilgisayarı bağla"),
    ("On your phone: WhatsApp > Linked devices > Link a device", "Telefonunuzda: WhatsApp > Bağlı cihazlar > Cihaz bağla"),
    ("Or link with your phone number (country code, digits only):", "Ya da telefon numaranızla bağlanın (ülke koduyla, yalnızca rakam):"),
    ("Get pairing code", "Eşleştirme kodu al"),
    ("Open", "Aç"),
    ("Hide message text in notifications", "Bildirimlerde mesaj metnini gizle"),
    ("Quit", "Çıkış"),
    ("{count} unread", "{count} okunmamış"),
    ("Theme", "Tema"),
    ("Follow Windows", "Windows'a uy"),
    ("Light", "Açık"),
    ("Dark", "Koyu"),
    ("Language", "Dil"),
    ("Text size", "Yazı boyutu"),
    ("The tray menu changes language after a restart.", "Tepsi menüsünün dili yeniden başlatınca değişir."),
    ("Downloaded media: {size} MB", "İndirilen medya: {size} MB"),
    ("Clear downloaded media", "İndirilen medyayı temizle"),
    ("Clear downloaded media?", "İndirilen medya temizlensin mi?"),
    ("Files you have not saved elsewhere are removed. Most can be downloaded again.", "Başka yere kaydetmediğiniz dosyalar silinir. Çoğu yeniden indirilebilir."),
    ("Version {version}", "Sürüm {version}"),
    ("Unofficial client, not affiliated with WhatsApp or Meta.", "Resmi olmayan istemci; WhatsApp veya Meta ile bağlantılı değildir."),
    ("Photo", "Fotoğraf"),
    ("Video", "Video"),
    ("Audio", "Ses"),
    ("Voice message", "Sesli mesaj"),
    ("Document", "Belge"),
    ("Sticker", "Çıkartma"),
    ("Group", "Grup"),
    ("Unknown contact", "Bilinmeyen kişi"),
    ("You", "Siz"),
    ("message not sent", "mesaj gönderilemedi"),
    ("file not sent", "dosya gönderilemedi"),
    ("download failed", "indirme başarısız"),
    ("the file is empty or larger than 100 MB", "dosya boş veya 100 MB'tan büyük"),
    ("this attachment is no longer available", "bu ek artık kullanılamıyor"),
    ("the connection stopped; restart the application", "bağlantı durdu; uygulamayı yeniden başlatın"),
    ("the server refused the change (code {code}); privacy settings may prevent adding", "sunucu değişikliği reddetti (kod {code}); gizlilik ayarları eklemeyi engelliyor olabilir"),
    ("WhatsApp refused the pairing code request. Try again later or scan the QR code.", "WhatsApp eşleştirme kodu isteğini reddetti. Daha sonra deneyin veya QR kodu okutun."),
];

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::turkish;

    fn sources(dir: &Path, all: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, all);
            } else if path.extension().is_some_and(|e| e == "rs") && !path.ends_with("i18n.rs") {
                all.push(std::fs::read_to_string(path).unwrap());
            }
        }
    }

    /// Every `t("...")` in the code must have a translation with the same placeholders.
    #[test]
    fn every_string_is_translated() {
        let mut all = Vec::new();
        sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut all);
        let mut found = 0;
        for source in &all {
            for (at, _) in source.match_indices("t(") {
                let before = source[..at].chars().last();
                if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                    continue;
                }
                let Some(rest) = source[at + 2..].trim_start().strip_prefix('"') else {
                    continue;
                };
                let english = &rest[..rest.find('"').unwrap()];
                let translation = turkish(english);
                assert!(translation.is_some(), "no translation for {english:?}");
                for name in english.split('{').skip(1) {
                    let name = format!("{{{}}}", name.split('}').next().unwrap());
                    assert!(translation.unwrap().contains(&name), "{english:?}");
                }
                found += 1;
            }
        }
        assert!(found > 100, "only {found} strings found");
    }
}
