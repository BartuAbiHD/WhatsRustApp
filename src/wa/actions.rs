//! Things the user asked for that need the network.

use std::{collections::HashMap, path::Path};

use anyhow::{Context, Result, anyhow, bail};
use whatsapp_rust::download::Downloadable;
use whatsapp_rust::{
    MediaRetryResult, MediaReuploadRequest, UploadOptions,
    download::{ClientDownloadError, DownloadLimits, MediaType},
    prelude::*,
    proto_helpers::build_quote_context,
    waproto::protobuf::MessageField,
};

use super::{SharedStore, content, lock};
use crate::i18n::t;
use crate::{
    media,
    model::{Attachment, Kind, ME, Message, Quote, Status, is_group},
};

/// Largest file we download or upload.
pub const MAX_FILE: u64 = 100 * 1024 * 1024;

pub struct Target {
    pub chat: String,
    pub id: String,
    pub sender: String,
    pub from_me: bool,
}

fn parse_jid(id: &str) -> Result<Jid> {
    id.parse().map_err(|_| anyhow!("invalid chat id"))
}

fn stored(store: &SharedStore, chat: &str, id: &str) -> Result<Option<wa::Message>> {
    let raw = lock(store).raw(chat, id)?;
    raw.map(|raw| wa::Message::decode_from_slice(&raw).context("stored message is damaged"))
        .transpose()
}

/// The sender as WhatsApp addresses it, for quotes, reactions and receipts.
fn sender_jid(client: &Client, target: &Target) -> Result<Jid> {
    if target.from_me {
        client
            .pn()
            .map(|jid| jid.to_non_ad())
            .context("not logged in")
    } else {
        parse_jid(&target.sender)
    }
}

/// What the composer produced.
pub struct Draft {
    pub text: String,
    /// The quoted message and its text.
    pub reply: Option<(Target, String)>,
    /// `(name as typed, member id)`.
    pub mentions: Vec<(String, String)>,
}

/// Replaces "@Name" with the "@number" form used on the wire and lists who was mentioned.
pub fn wire_mentions(text: &str, mentions: &[(String, String)]) -> (String, Vec<String>) {
    let mut text = text.to_owned();
    let mut ids = Vec::new();
    // Longest first, so "@Ann Lee" is not consumed by "@Ann".
    let mut sorted: Vec<_> = mentions.iter().collect();
    sorted.sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));
    for (name, id) in sorted {
        let typed = format!("@{name}");
        if text.contains(&typed) {
            let user = id.split('@').next().unwrap_or_default();
            text = text.replace(&typed, &format!("@{user}"));
            ids.push(id.clone());
        }
    }
    (text, ids)
}

pub async fn send_text(
    client: &Client,
    store: &SharedStore,
    chat: &str,
    draft: Draft,
    local_id: &str,
) -> Result<()> {
    let sent = async {
        let to = parse_jid(chat)?;
        let (text, mentioned) = wire_mentions(&draft.text, &draft.mentions);
        let mut context = match &draft.reply {
            None => None,
            Some((target, quoted_text)) => {
                let original = stored(store, chat, &target.id)?
                    .unwrap_or_else(|| wa::Message::text(quoted_text.clone()));
                Some(build_quote_context(
                    target.id.clone(),
                    sender_jid(client, target)?.to_string(),
                    &original,
                ))
            }
        };
        if !mentioned.is_empty() {
            context.get_or_insert_default().mentioned_jid = mentioned;
        }
        let message = match context {
            None => wa::Message::text(text),
            Some(context) => {
                let mut extended = wa::message::ExtendedTextMessage::default();
                extended.text = Some(text);
                extended.context_info = MessageField::some(context);
                let mut message = wa::Message::default();
                message.extended_text_message = MessageField::some(extended);
                message
            }
        };
        let raw = message.encode_to_vec();
        let result = client.send_message(to, message).await?;
        Ok::<_, anyhow::Error>((result.message_id.to_string(), raw))
    }
    .await;
    let store = lock(store);
    match sent {
        Ok((id, raw)) => {
            store.confirm_sent(chat, local_id, &id)?;
            store.set_raw(chat, &id, &raw)?;
            Ok(())
        }
        Err(error) => {
            store.mark_failed(chat, local_id)?;
            Err(error.context(t("message not sent")))
        }
    }
}

/// Adds a message we just sent to the local history.
fn record(store: &SharedStore, chat: &str, id: &str, message: &wa::Message) -> Result<Attachment> {
    let content = content::parse(message).context("unsupported message")?;
    let attachment = content.attachment.clone();
    let store = lock(store);
    store.insert(&Message {
        id: id.to_owned(),
        chat: chat.to_owned(),
        sender: chat.to_owned(),
        from_me: true,
        timestamp: chrono::Utc::now().timestamp(),
        text: content.text,
        status: Status::Sent,
        attachment: content.attachment,
        quote: content.quote.map(|(_, text)| Quote {
            sender: ME.to_owned(),
            author: String::new(),
            text,
        }),
        ..Message::default()
    })?;
    store.set_raw(chat, id, &message.encode_to_vec())?;
    Ok(attachment)
}

pub async fn send_file(
    client: &Client,
    store: &SharedStore,
    media_dir: &Path,
    chat: &str,
    name: &str,
    data: Vec<u8>,
    caption: String,
) -> Result<()> {
    if data.is_empty() || data.len() as u64 > MAX_FILE {
        bail!("{}", t("the file is empty or larger than 100 MB"));
    }
    let to = parse_jid(chat)?;
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(media::safe_ext)
        .unwrap_or_else(|| "bin".to_owned());
    let (kind, media_type, mime) = match ext.as_str() {
        "jpg" | "jpeg" => (Kind::Image, MediaType::Image, "image/jpeg"),
        "png" => (Kind::Image, MediaType::Image, "image/png"),
        "mp4" => (Kind::Video, MediaType::Video, "video/mp4"),
        "mp3" => (Kind::Audio, MediaType::Audio, "audio/mpeg"),
        "m4a" => (Kind::Audio, MediaType::Audio, "audio/mp4"),
        "pdf" => (Kind::Document, MediaType::Document, "application/pdf"),
        _ => (
            Kind::Document,
            MediaType::Document,
            "application/octet-stream",
        ),
    };
    let caption = (!caption.is_empty()).then_some(caption);
    // Only images need decoding, for their size and preview.
    let preview = (kind == Kind::Image)
        .then(|| thumbnail(&data))
        .transpose()?;
    let up = client
        .upload(data.clone(), media_type, UploadOptions::default())
        .await?;

    let mut message = wa::Message::default();
    macro_rules! uploaded {
        ($m:ident) => {{
            $m.url = Some(up.url.clone());
            $m.direct_path = Some(up.direct_path.clone());
            $m.media_key = Some(up.media_key.to_vec().into());
            $m.file_enc_sha256 = Some(up.file_enc_sha256.to_vec().into());
            $m.file_sha256 = Some(up.file_sha256.to_vec().into());
            $m.file_length = Some(up.file_length);
            $m.media_key_timestamp = Some(up.media_key_timestamp);
            $m.mimetype = Some(mime.to_owned());
        }};
    }
    match kind {
        Kind::Image => {
            let mut m = wa::message::ImageMessage::default();
            uploaded!(m);
            m.caption = caption;
            if let Some((width, height, jpeg)) = preview {
                m.width = Some(width);
                m.height = Some(height);
                m.jpeg_thumbnail = Some(jpeg);
            }
            message.image_message = MessageField::some(m);
        }
        Kind::Video => {
            let mut m = wa::message::VideoMessage::default();
            uploaded!(m);
            m.caption = caption;
            message.video_message = MessageField::some(m);
        }
        Kind::Audio => {
            let mut m = wa::message::AudioMessage::default();
            uploaded!(m);
            message.audio_message = MessageField::some(m);
        }
        _ => {
            let mut m = wa::message::DocumentMessage::default();
            uploaded!(m);
            m.file_name = Some(name.to_owned());
            m.title = Some(name.to_owned());
            m.caption = caption;
            message.document_message = MessageField::some(m);
        }
    }
    let result = client.send_message(to, message.clone()).await?;
    let id = result.message_id.to_string();
    let attachment = record(store, chat, &id, &message)?;
    std::fs::create_dir_all(media_dir)?;
    std::fs::write(media::cache_path(media_dir, chat, &id, &attachment), data)?;
    Ok(())
}

/// `(width, height, small JPEG)`.
fn thumbnail(data: &[u8]) -> Result<(u32, u32, Vec<u8>)> {
    let image = image::load_from_memory(data).context("not a readable image")?;
    let small = image.thumbnail(72, 72).into_rgb8();
    let mut jpeg = std::io::Cursor::new(Vec::new());
    small.write_to(&mut jpeg, image::ImageFormat::Jpeg)?;
    Ok((image.width(), image.height(), jpeg.into_inner()))
}

/// Downloads an attachment into the cache. WhatsApp keeps uploads for a limited time; when
/// the user asked (`ask_phone`), the phone is told to upload an expired one again.
pub async fn download(
    client: &Client,
    store: &SharedStore,
    media_dir: &Path,
    source: &Target,
    attachment: &Attachment,
    ask_phone: bool,
) -> Result<()> {
    let target = media::cache_path(media_dir, &source.chat, &source.id, attachment);
    if target.exists() {
        return Ok(());
    }
    let message = stored(store, &source.chat, &source.id)?
        .context(t("this attachment is no longer available"))?;
    let data = match fetch(client, item(&message)?).await {
        Ok(data) => data,
        Err(ClientDownloadError::ReferenceRejected(_)) if ask_phone => {
            let fresh = reupload(client, source, message).await.context(t(
                "the file has expired and the phone could not send it again",
            ))?;
            let data = fetch(client, item(&fresh)?).await?;
            lock(store).set_raw(&source.chat, &source.id, &fresh.encode_to_vec())?;
            data
        }
        Err(ClientDownloadError::ReferenceRejected(_)) => {
            bail!("{}", t("the file has expired on the server"))
        }
        Err(error) => return Err(error.into()),
    };
    std::fs::create_dir_all(media_dir)?;
    // Rename so a half written file is never mistaken for a complete one.
    let partial = target.with_extension("part");
    std::fs::write(&partial, data)?;
    std::fs::rename(partial, target)?;
    Ok(())
}

async fn fetch(client: &Client, item: &dyn Downloadable) -> Result<Vec<u8>, ClientDownloadError> {
    let limits = DownloadLimits::new(MAX_FILE + 1024, MAX_FILE);
    client.download(item, limits).await
}

fn item(message: &wa::Message) -> Result<&dyn Downloadable> {
    content::downloadable(message).context("nothing to download")
}

async fn reupload(client: &Client, source: &Target, message: wa::Message) -> Result<wa::Message> {
    let chat = parse_jid(&source.chat)?;
    let sender = if is_group(&source.chat) {
        Some(sender_jid(client, source)?)
    } else {
        None
    };
    let reference = MessageRef::new(
        &chat,
        MessageId::new(&source.id)?,
        sender.as_ref(),
        source.from_me,
    )?;
    let key = content::media_key(&message).context("the message has no media key")?;
    let request = MediaReuploadRequest {
        target: reference,
        media_key: &key,
    };
    match client.media_reupload().request(&request).await? {
        MediaRetryResult::Success { direct_path, .. } => {
            Ok(content::with_direct_path(message, direct_path))
        }
        _ => bail!("{}", t("the phone no longer has this file")),
    }
}

pub async fn react(
    client: &Client,
    store: &SharedStore,
    target: &Target,
    emoji: &str,
) -> Result<()> {
    let chat = parse_jid(&target.chat)?;
    let sender = if is_group(&target.chat) {
        Some(sender_jid(client, target)?)
    } else {
        None
    };
    let reference = MessageRef::new(
        &chat,
        MessageId::new(&target.id)?,
        sender.as_ref(),
        target.from_me,
    )?;
    client.send_reaction(&reference, emoji).await?;
    lock(store).set_reaction(&target.chat, &target.id, ME, emoji)?;
    Ok(())
}

pub async fn edit(
    client: &Client,
    store: &SharedStore,
    chat: &str,
    id: &str,
    text: String,
) -> Result<()> {
    let jid = parse_jid(chat)?;
    let reference = MessageRef::new(&jid, MessageId::new(id)?, None, true)?;
    let message = wa::Message::text(text.clone());
    let raw = message.encode_to_vec();
    client
        .edit_message(EditRequest::new(reference, message))
        .await?;
    let store = lock(store);
    store.edit(chat, id, true, ME, &text)?;
    store.set_raw(chat, id, &raw)?;
    Ok(())
}

/// Delete one of our own messages for everyone.
pub async fn revoke(
    client: &Client,
    store: &SharedStore,
    media_dir: &Path,
    chat: &str,
    id: &str,
    attachment: &Attachment,
) -> Result<()> {
    let jid = parse_jid(chat)?;
    let reference = MessageRef::new(&jid, MessageId::new(id)?, None, true)?;
    client.revoke_message(&reference).await?;
    lock(store).delete_for_everyone(chat, id, Some((true, ME)))?;
    remove_cached(media_dir, chat, id, attachment);
    Ok(())
}

pub fn remove_cached(media_dir: &Path, chat: &str, id: &str, attachment: &Attachment) {
    if attachment.kind != Kind::Text {
        let path = media::cache_path(media_dir, chat, id, attachment);
        if let Err(error) = std::fs::remove_file(path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            log::warn!("could not remove a cached attachment: {error}");
        }
    }
}

pub async fn forward(
    client: &Client,
    store: &SharedStore,
    media_dir: &Path,
    source: (&str, &str),
    text: &str,
    attachment: &Attachment,
    to: &str,
) -> Result<()> {
    let (chat, id) = source;
    let message = match stored(store, chat, id)? {
        Some(original) => original.prepare_for_forward(),
        None if attachment.kind == Kind::Text => wa::Message::text(text),
        None => bail!("{}", t("this attachment is no longer available")),
    };
    let result = client.send_message(parse_jid(to)?, message.clone()).await?;
    let new_id = result.message_id.to_string();
    let copied = record(store, to, &new_id, &message)?;
    let cached = media::cache_path(media_dir, chat, id, attachment);
    if cached.exists() {
        std::fs::copy(cached, media::cache_path(media_dir, to, &new_id, &copied))?;
    }
    Ok(())
}

pub async fn mark_read(
    client: &Client,
    store: &SharedStore,
    chat: &str,
    unread: u32,
) -> Result<()> {
    let latest = lock(store).latest_incoming(chat, unread)?;
    let jid = parse_jid(chat)?;
    let mut by_sender = HashMap::<&str, Vec<&str>>::new();
    for (sender, id) in &latest {
        by_sender.entry(sender).or_default().push(id);
    }
    for (sender, ids) in by_sender {
        let sender: Option<Jid> = is_group(chat).then(|| sender.parse().ok()).flatten();
        client.mark_as_read(&jid, sender.as_ref(), &ids).await?;
    }
    lock(store).set_unread(chat, 0)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::wire_mentions;

    #[test]
    fn longer_names_win() {
        let mentions = [
            ("Ann".to_owned(), "1@lid".to_owned()),
            ("Ann Lee".to_owned(), "2@lid".to_owned()),
            ("Gone".to_owned(), "3@lid".to_owned()),
        ];
        let (text, ids) = wire_mentions("hi @Ann Lee and @Ann", &mentions);
        assert_eq!(text, "hi @2 and @1");
        assert_eq!(ids, ["2@lid", "1@lid"]);
    }
}
