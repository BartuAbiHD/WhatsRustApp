//! Reading and building protocol messages.

use std::path::Path;

use whatsapp_rust::{download::Downloadable, prelude::*};

use crate::{
    media::safe_ext,
    model::{Attachment, Kind},
};

pub struct Content {
    pub text: String,
    pub attachment: Attachment,
    /// `(quoted sender id as sent, quoted text)`.
    pub quote: Option<(String, String)>,
    /// Ids mentioned with "@number" in the text.
    pub mentions: Vec<String>,
}

fn length(seconds: Option<u32>) -> String {
    seconds
        .map(|s| format!("{}:{:02}", s / 60, s % 60))
        .unwrap_or_default()
}

fn mime_ext(mime: Option<&str>, fallback: &str) -> String {
    let subtype = mime
        .and_then(|m| m.split(';').next())
        .and_then(|m| m.split('/').nth(1))
        .unwrap_or(fallback);
    match subtype {
        "jpeg" => "jpg",
        "mpeg" => "mp3",
        "mp4" if mime.is_some_and(|m| m.starts_with("audio")) => "m4a",
        "quicktime" => "mov",
        "3gpp" => "3gp",
        other => other,
    }
    .to_owned()
}

/// `None` for protocol traffic that is not a chat message.
pub fn parse(message: &wa::Message) -> Option<Content> {
    let base = message.get_base_message();
    let mut attachment = Attachment::default();
    let mut text = message.text_content().unwrap_or_default().to_owned();
    let context;
    if let Some(m) = base.image_message.as_option() {
        attachment.kind = Kind::Image;
        attachment.ext = mime_ext(m.mimetype.as_deref(), "jpg");
        text = m.caption.clone().unwrap_or_default();
        context = m.context_info.as_option();
    } else if let Some(m) = base.video_message.as_option() {
        attachment.kind = Kind::Video;
        attachment.ext = mime_ext(m.mimetype.as_deref(), "mp4");
        attachment.detail = length(m.seconds);
        text = m.caption.clone().unwrap_or_default();
        context = m.context_info.as_option();
    } else if let Some(m) = base.audio_message.as_option() {
        attachment.kind = if m.ptt == Some(true) {
            Kind::Voice
        } else {
            Kind::Audio
        };
        attachment.ext = mime_ext(m.mimetype.as_deref(), "ogg");
        attachment.detail = length(m.seconds);
        context = m.context_info.as_option();
    } else if let Some(m) = base.document_message.as_option() {
        attachment.kind = Kind::Document;
        attachment.detail = m.file_name.clone().unwrap_or_default();
        attachment.ext = Path::new(&attachment.detail)
            .extension()
            .and_then(|e| e.to_str())
            .map(safe_ext)
            .unwrap_or_else(|| "bin".to_owned());
        text = m.caption.clone().unwrap_or_default();
        context = m.context_info.as_option();
    } else if let Some(m) = base.sticker_message.as_option() {
        attachment.kind = Kind::Sticker;
        attachment.ext = "webp".to_owned();
        context = m.context_info.as_option();
    } else if base.contact_message.as_option().is_some() {
        text = "[Contact]".to_owned();
        context = None;
    } else if base.location_message.as_option().is_some() {
        text = "[Location]".to_owned();
        context = None;
    } else if !text.is_empty() {
        context = base
            .extended_text_message
            .as_option()
            .and_then(|m| m.context_info.as_option());
    } else {
        return None;
    }
    attachment.ext = if attachment.kind == Kind::Text {
        String::new()
    } else {
        safe_ext(&attachment.ext)
    };

    let mentions = context
        .map(|context| context.mentioned_jid.clone())
        .unwrap_or_default();
    let quote = context.and_then(|context| {
        context.stanza_id.as_ref()?;
        let quoted = parse(context.quoted_message.as_option()?)?;
        let text = if quoted.text.is_empty() {
            quoted.attachment.kind.label().to_owned()
        } else {
            quoted.text
        };
        Some((context.participant.clone().unwrap_or_default(), text))
    });
    Some(Content {
        text,
        attachment,
        quote,
        mentions,
    })
}

/// The part of a message that can be downloaded.
pub fn downloadable(message: &wa::Message) -> Option<&dyn Downloadable> {
    let base = message.get_base_message();
    if let Some(m) = base.image_message.as_option() {
        Some(m)
    } else if let Some(m) = base.video_message.as_option() {
        Some(m)
    } else if let Some(m) = base.audio_message.as_option() {
        Some(m)
    } else if let Some(m) = base.document_message.as_option() {
        Some(m)
    } else {
        base.sticker_message
            .as_option()
            .map(|m| m as &dyn Downloadable)
    }
}

/// The key of the downloadable part, needed to ask for a new upload.
pub fn media_key(message: &wa::Message) -> Option<[u8; 32]> {
    let base = message.get_base_message();
    let key = if let Some(m) = base.image_message.as_option() {
        m.media_key.as_ref()
    } else if let Some(m) = base.video_message.as_option() {
        m.media_key.as_ref()
    } else if let Some(m) = base.audio_message.as_option() {
        m.media_key.as_ref()
    } else if let Some(m) = base.document_message.as_option() {
        m.media_key.as_ref()
    } else {
        base.sticker_message.as_option()?.media_key.as_ref()
    };
    key?.as_slice().try_into().ok()
}

/// The message pointing at a fresh upload of the same file.
pub fn with_direct_path(message: wa::Message, path: String) -> wa::Message {
    let mut base = message.into_base_message();
    // The old full URL would otherwise still name the expired copy.
    macro_rules! replace {
        ($($field:ident),*) => {$(
            if let Some(m) = base.$field.as_option_mut() {
                m.direct_path = Some(path.clone());
                m.url = None;
            }
        )*};
    }
    replace!(
        image_message,
        video_message,
        audio_message,
        document_message,
        sticker_message
    );
    base
}
