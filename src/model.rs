//! Application types. `whatsapp-rust` types never leave the `wa` module.

use crate::i18n::t;

/// Delivery state of an outgoing message. Ordered: a state is never downgraded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Status {
    Failed,
    #[default]
    Pending,
    Sent,
    Delivered,
    Read,
}

impl Status {
    pub fn from_db(value: i64) -> Self {
        match value {
            0 => Self::Failed,
            2 => Self::Sent,
            3 => Self::Delivered,
            4 => Self::Read,
            _ => Self::Pending,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Chat {
    pub id: String,
    pub name: String,
    pub preview: String,
    pub timestamp: i64,
    pub unread: u32,
    pub pinned: bool,
    pub archived: bool,
    pub muted: bool,
}

/// A message found by search.
#[derive(Clone, Debug)]
pub struct Hit {
    pub chat: String,
    pub chat_name: String,
    pub id: String,
    pub text: String,
    pub timestamp: i64,
}

#[derive(Clone, Debug)]
pub struct Member {
    /// Id as the server addresses the member; used for group actions and mentions.
    pub id: String,
    pub name: String,
    pub admin: bool,
    pub me: bool,
}

#[derive(Clone, Debug, Default)]
pub struct GroupInfo {
    pub chat: String,
    pub subject: String,
    pub description: String,
    pub members: Vec<Member>,
    pub am_admin: bool,
}

/// Mute end meaning "until unmuted".
pub const MUTE_FOREVER: i64 = -1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Text,
    Image,
    Video,
    Audio,
    Voice,
    Document,
    Sticker,
}

impl Kind {
    pub fn from_db(value: i64) -> Self {
        match value {
            1 => Self::Image,
            2 => Self::Video,
            3 => Self::Audio,
            4 => Self::Voice,
            5 => Self::Document,
            6 => Self::Sticker,
            _ => Self::Text,
        }
    }

    /// Shown in previews and quotes for messages without their own text.
    pub fn label(self) -> &'static str {
        match self {
            Self::Text => "",
            Self::Image => t("Photo"),
            Self::Video => t("Video"),
            Self::Audio => t("Audio"),
            Self::Voice => t("Voice message"),
            Self::Document => t("Document"),
            Self::Sticker => t("Sticker"),
        }
    }
}

/// Attachment metadata. The bytes live in the media cache once downloaded.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Attachment {
    pub kind: Kind,
    /// File name of a document, or the length of audio and video ("0:12").
    pub detail: String,
    /// Extension of the cached file, chosen by us and never taken as-is from the sender.
    pub ext: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Quote {
    /// Sender id of the quoted message, or [`ME`].
    pub sender: String,
    /// Display name, filled in when read from the store.
    pub author: String,
    pub text: String,
}

/// Sender id used for the linked account in quotes and reactions.
pub const ME: &str = "me";

#[derive(Clone, Debug, Default)]
pub struct Message {
    pub id: String,
    pub chat: String,
    /// Sender id; only meaningful for incoming group messages.
    pub sender: String,
    pub sender_name: String,
    pub from_me: bool,
    pub timestamp: i64,
    /// Body or caption.
    pub text: String,
    pub status: Status,
    pub attachment: Attachment,
    pub quote: Option<Quote>,
    /// `(emoji, count)`.
    pub reactions: Vec<(String, u32)>,
    pub edited: bool,
    pub deleted: bool,
}

pub fn is_group(chat: &str) -> bool {
    chat.ends_with("@g.us")
}

/// Human readable fallback for an id without a known name.
pub fn fallback_name(id: &str) -> String {
    match id.split_once('@') {
        Some((user, "s.whatsapp.net")) => format!("+{user}"),
        Some((_, "g.us")) => t("Group").to_owned(),
        _ => t("Unknown contact").to_owned(),
    }
}
