//! The media cache and rules for handling files that came from other people.

use std::path::{Path, PathBuf};

use crate::model::{Attachment, Kind};

/// Cache location of a message's attachment. Ids come from the network, so they are reduced
/// to a safe character set before becoming a file name.
pub fn cache_path(dir: &Path, chat: &str, id: &str, attachment: &Attachment) -> PathBuf {
    let safe = |text: &str| -> String {
        text.chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
            .take(64)
            .collect()
    };
    dir.join(format!(
        "{}_{}.{}",
        safe(chat),
        safe(id),
        safe_ext(&attachment.ext)
    ))
}

pub fn safe_ext(ext: &str) -> String {
    let ext = ext.to_ascii_lowercase();
    if !ext.is_empty() && ext.len() <= 8 && ext.bytes().all(|b| b.is_ascii_alphanumeric()) {
        ext
    } else {
        "bin".to_owned()
    }
}

/// Whether handing the file to its default program is acceptable. Anything that could run
/// code can only be saved, never opened from the chat.
pub fn can_open(attachment: &Attachment) -> bool {
    let allowed: &[&str] = match attachment.kind {
        Kind::Text => &[],
        Kind::Image | Kind::Sticker => &["jpg", "jpeg", "png", "webp", "gif"],
        Kind::Video => &["mp4", "3gp", "mov", "webm"],
        Kind::Audio | Kind::Voice => &["ogg", "mp3", "m4a", "aac", "wav", "opus"],
        Kind::Document => &[
            "pdf", "txt", "docx", "xlsx", "pptx", "odt", "png", "jpg", "jpeg",
        ],
    };
    allowed.contains(&safe_ext(&attachment.ext).as_str())
}

/// A sender-supplied name, made safe as a suggestion in the save dialog.
pub fn safe_file_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            // Direction overrides are used to disguise extensions.
            let hidden = c.is_control()
                || matches!(c, '\u{200e}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
            if hidden || r#"<>:"/\|?*"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned.trim_matches([' ', '.']);
    if cleaned.is_empty() {
        "file".to_owned()
    } else {
        cleaned.chars().take(120).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostile_names_stay_inside_the_cache() {
        let attachment = Attachment {
            kind: Kind::Document,
            ext: "..\\x".into(),
            ..Attachment::default()
        };
        let path = cache_path(Path::new("cache"), "../../a", "..\\b", &attachment);
        assert_eq!(path, Path::new("cache").join("a_b.bin"));
    }

    #[test]
    fn executables_are_never_opened() {
        let mut attachment = Attachment {
            kind: Kind::Document,
            ..Attachment::default()
        };
        for ext in ["exe", "bat", "lnk", "html", "js", "docm"] {
            attachment.ext = ext.into();
            assert!(!can_open(&attachment), "{ext}");
        }
        attachment.ext = "PDF".into();
        assert!(can_open(&attachment));
    }

    #[test]
    fn save_names_are_cleaned() {
        let name = safe_file_name("..\\..\\evil\u{202e}fdp.exe");
        assert_eq!(name, "_.._evil_fdp.exe");
    }
}
