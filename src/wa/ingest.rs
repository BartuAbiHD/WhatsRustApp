//! Turns protocol events into rows in the store.

use std::sync::Arc;

use anyhow::Result;
use whatsapp_rust::{
    prelude::*,
    types::{
        events::{BatchOrigin, LazyHistorySync},
        message::EditAttribute,
        presence::{ChatActivity, PresenceStatus, ReceiptType},
    },
    wacore_binary::JidExt,
};

use super::{Notify, SharedStore, Update, content, lock};
use crate::i18n::t;
use crate::{
    model::{ME, MUTE_FOREVER, Message, Quote, Status, is_group},
    store::NameSource,
};

pub(super) async fn apply(
    event: &Event,
    client: &Arc<Client>,
    store: &SharedStore,
    notify: &Notify,
) -> Result<()> {
    match event {
        Event::PairingQrCode(qr) => notify(Update::Qr(qr.code.clone())),
        Event::PairingCode(code) => notify(Update::PairCode(code.code.clone())),
        Event::PairingCodeError(_) => notify(Update::Error(
            t("WhatsApp refused the pairing code request. Try again later or scan the QR code.")
                .into(),
        )),
        Event::Connected(_) => notify(Update::Connected),
        Event::Disconnected(_) => notify(Update::Disconnected),
        Event::Messages(batch) => {
            for inbound in batch.iter() {
                let live = matches!(batch.origin, BatchOrigin::Live);
                live_message(inbound, client, store, notify, live).await?;
            }
            notify(Update::Changed);
        }
        Event::Receipt(receipt) => {
            let chat = canonical(client, &receipt.source.chat, None).await;
            let store = lock(store);
            match receipt.r#type {
                ReceiptType::Delivered | ReceiptType::Read | ReceiptType::Played => {
                    let status = if matches!(receipt.r#type, ReceiptType::Delivered) {
                        Status::Delivered
                    } else {
                        Status::Read
                    };
                    for id in &receipt.message_ids {
                        store.set_status(&chat, id.as_str(), status)?;
                    }
                }
                // Read on another of our own devices.
                ReceiptType::ReadSelf | ReceiptType::PlayedSelf => store.set_unread(&chat, 0)?,
                _ => return Ok(()),
            }
            notify(Update::Changed);
        }
        Event::ContactUpdate(update) => {
            let id = canonical(client, &update.jid, None).await;
            if let Some(name) = update.action.full_name.as_deref() {
                lock(store).set_contact(&id, name, NameSource::Contact)?;
                notify(Update::Changed);
            }
        }
        Event::MarkChatAsReadUpdate(update) => {
            let chat = canonical(client, &update.jid, None).await;
            if update.action.read == Some(true) {
                lock(store).set_unread(&chat, 0)?;
                notify(Update::Changed);
            }
        }
        Event::HistorySync(history) => {
            history_sync(history, client, store, notify).await?;
            notify(Update::Changed);
        }
        Event::PinUpdate(update) => {
            let chat = canonical(client, &update.jid, None).await;
            lock(store).set_pinned(&chat, update.action.pinned == Some(true))?;
            notify(Update::Changed);
        }
        Event::ArchiveUpdate(update) => {
            let chat = canonical(client, &update.jid, None).await;
            lock(store).set_archived(&chat, update.action.archived == Some(true))?;
            notify(Update::Changed);
        }
        Event::MuteUpdate(update) => {
            let chat = canonical(client, &update.jid, None).await;
            let until = if update.action.muted == Some(true) {
                mute_end(update.action.mute_end_timestamp.unwrap_or(-1))
            } else {
                0
            };
            lock(store).set_muted_until(&chat, until)?;
            notify(Update::Changed);
        }
        Event::ChatPresence(update) => {
            let chat = canonical(client, &update.source.chat, None).await;
            let who = canonical(client, &update.source.sender, None).await;
            let who = lock(store).display_name(&who)?;
            notify(Update::Typing {
                chat,
                who,
                active: !matches!(update.state, ChatActivity::Idle),
            });
        }
        Event::Presence(update) => {
            notify(Update::Presence {
                chat: canonical(client, &update.from, None).await,
                online: matches!(update.status, PresenceStatus::Available),
                last_seen: update.last_seen.map(|time| time.as_secs()),
            });
        }
        Event::GroupUpdate(update) => {
            // Fetched off the event loop: it is a network round trip.
            let (client, store, notify) = (client.clone(), store.clone(), notify.clone());
            let chat = update.group_jid.to_non_ad_string();
            tokio::spawn(async move {
                match super::social::group_info(&client, &store, &chat).await {
                    Ok(info) => {
                        notify(Update::Group(info));
                        notify(Update::Changed);
                    }
                    Err(error) => log::debug!("could not refresh a group: {error:#}"),
                }
            });
        }
        _ => {}
    }
    Ok(())
}

/// Server mute ends come as milliseconds or seconds; -1 or "never" means forever.
fn mute_end(value: i64) -> i64 {
    match value {
        v if v < 0 => MUTE_FOREVER,
        v if v > 100_000_000_000 => v / 1000,
        v => v,
    }
}

/// One id per conversation: the phone number id when known, otherwise whatever we got.
pub(super) async fn canonical(client: &Client, jid: &Jid, alternative: Option<&Jid>) -> String {
    if jid.is_lid() {
        if let Some(pn) = alternative.filter(|a| a.is_pn()) {
            return pn.to_non_ad_string();
        }
        if let Ok(Some(entry)) = client.get_lid_pn_entry(jid).await {
            return Jid::pn(&*entry.phone_number).to_non_ad_string();
        }
    }
    jid.to_non_ad_string()
}

/// Resolves who a quote refers to; ourselves become [`ME`].
async fn quote(client: &Client, quote: Option<(String, String)>) -> Option<Quote> {
    let (participant, text) = quote?;
    let sender = match participant.parse::<Jid>() {
        Ok(jid) => {
            let own = [client.pn(), client.lid()]
                .iter()
                .flatten()
                .any(|own| own.user == jid.user);
            if own {
                ME.to_owned()
            } else {
                canonical(client, &jid, None).await
            }
        }
        Err(_) => String::new(),
    };
    Some(Quote {
        sender,
        author: String::new(),
        text,
    })
}

/// Shows mentions with names instead of numbers.
async fn named_mentions(
    client: &Client,
    store: &SharedStore,
    mut text: String,
    mentions: &[String],
) -> Result<String> {
    for mention in mentions {
        let Ok(jid) = mention.parse::<Jid>() else {
            continue;
        };
        let own = [client.pn(), client.lid()]
            .iter()
            .flatten()
            .any(|own| own.user == jid.user);
        let name = if own {
            t("You").to_owned()
        } else {
            let id = canonical(client, &jid, None).await;
            lock(store).display_name(&id)?
        };
        text = text.replace(&format!("@{}", jid.user), &format!("@{name}"));
    }
    Ok(text)
}

/// Applies reactions, edits and deletions. Returns `false` for ordinary messages.
fn action(inbound: &InboundMessage, store: &SharedStore, chat: &str, sender: &str) -> Result<bool> {
    let from_me = inbound.info.source.is_from_me;
    let base = inbound.message.get_base_message();
    if let Some(reaction) = base.reaction_message.as_option() {
        if let Some(id) = reaction.key.as_option().and_then(|k| k.id.as_deref()) {
            let who = if from_me { ME } else { sender };
            let emoji = reaction.text.as_deref().unwrap_or_default();
            lock(store).set_reaction(chat, id, who, emoji)?;
        }
        return Ok(true);
    }
    let Some(protocol) = base.protocol_message.as_option() else {
        return Ok(false);
    };
    let Some(id) = protocol.key.as_option().and_then(|k| k.id.as_deref()) else {
        return Ok(true);
    };
    use wa::message::protocol_message::Type;
    match protocol.r#type {
        Some(Type::REVOKE) => {
            // Only a group admin may delete somebody else's message.
            let admin = is_group(chat) && inbound.info.edit == EditAttribute::AdminRevoke;
            let by = (!admin).then_some((from_me, sender));
            lock(store).delete_for_everyone(chat, id, by)?;
        }
        Some(Type::MESSAGE_EDIT) => {
            if let Some(edited) = protocol.edited_message.as_option()
                && let Some(content) = content::parse(edited)
            {
                let store = lock(store);
                if store.edit(chat, id, from_me, sender, &content.text)? {
                    store.set_raw(chat, id, &edited.encode_to_vec())?;
                }
            }
        }
        _ => {}
    }
    Ok(true)
}

async fn live_message(
    inbound: &InboundMessage,
    client: &Arc<Client>,
    store: &SharedStore,
    notify: &Notify,
    live: bool,
) -> Result<()> {
    let info = &inbound.info;
    let source = &info.source;
    if source.chat.is_status_broadcast() || source.chat.is_newsletter() {
        return Ok(());
    }
    let chat_alt = if source.is_from_me {
        source.recipient_alt.as_ref()
    } else {
        source.sender_alt.as_ref()
    };
    let chat = canonical(client, &source.chat, chat_alt).await;
    let sender = canonical(client, &source.sender, source.sender_alt.as_ref()).await;
    if action(inbound, store, &chat, &sender)? {
        return Ok(());
    }
    let Some(content) = content::parse(&inbound.message) else {
        return Ok(());
    };
    let quoted = quote(client, content.quote).await;
    let text = named_mentions(client, store, content.text, &content.mentions).await?;
    let preview_label = content.attachment.kind.label().to_owned();
    let needs_subject = {
        let store = lock(store);
        let original = source.chat.to_non_ad_string();
        store.merge_chat(&original, &chat)?;
        if !source.is_from_me {
            store.set_contact(&sender, &info.push_name, NameSource::Push)?;
        }
        let added = store.insert(&Message {
            id: info.id.to_string(),
            chat: chat.clone(),
            sender,
            sender_name: String::new(),
            from_me: source.is_from_me,
            timestamp: info.timestamp.as_secs(),
            text: text.clone(),
            status: if source.is_from_me {
                Status::Sent
            } else {
                Status::Delivered
            },
            attachment: content.attachment,
            quote: quoted,
            ..Message::default()
        })?;
        store.set_raw(&chat, &info.id, &inbound.message.encode_to_vec())?;
        if added && !source.is_from_me {
            store.add_unread(&chat)?;
            // Messages that piled up while we were away are not announced.
            if live {
                let preview = if text.is_empty() { preview_label } else { text };
                notify(Update::Incoming {
                    chat: chat.clone(),
                    text: preview,
                });
            }
        }
        is_group(&chat) && !store.has_subject(&chat)?
    };
    if needs_subject {
        // Fetched off the event loop: it is a network round trip.
        let (client, store, jid) = (client.clone(), store.clone(), source.chat.clone());
        tokio::spawn(async move {
            match client.groups().fetch_metadata(&jid).await {
                Ok(metadata) => {
                    if let Some(subject) = metadata.subject
                        && let Err(error) = lock(&store).set_subject(&chat, &subject)
                    {
                        log::error!("could not store a group name: {error:#}");
                    }
                }
                Err(error) => log::warn!("could not fetch group metadata: {error}"),
            }
        });
    }
    Ok(())
}

async fn history_sync(
    history: &LazyHistorySync,
    client: &Arc<Client>,
    store: &SharedStore,
    notify: &Notify,
) -> Result<()> {
    let mut stream = history.stream();
    while let Some(conversation) = stream.next_conversation()? {
        let Ok(jid) = conversation.id.parse::<Jid>() else {
            continue;
        };
        if jid.is_status_broadcast() || jid.is_newsletter() {
            continue;
        }
        let phone: Option<Jid> = conversation.pn_jid.as_deref().and_then(|p| p.parse().ok());
        let chat = canonical(client, &jid, phone.as_ref()).await;

        let mut messages = Vec::new();
        for entry in &conversation.messages {
            let Some(info) = entry.message.as_option() else {
                continue;
            };
            let (Some(key), Some(body)) = (info.key.as_option(), info.message.as_option()) else {
                continue;
            };
            let (Some(id), Some(content)) = (key.id.clone(), content::parse(body)) else {
                continue;
            };
            let from_me = key.from_me.unwrap_or(false);
            let participant = info.participant.as_deref().or(key.participant.as_deref());
            let sender = match participant.and_then(|p| p.parse::<Jid>().ok()) {
                Some(participant) => canonical(client, &participant, None).await,
                None => chat.clone(),
            };
            let message = Message {
                id,
                chat: chat.clone(),
                sender,
                sender_name: String::new(),
                from_me,
                timestamp: info.message_timestamp.unwrap_or(0) as i64,
                text: named_mentions(client, store, content.text, &content.mentions).await?,
                status: history_status(from_me, info.status),
                attachment: content.attachment,
                quote: quote(client, content.quote).await,
                ..Message::default()
            };
            let mut reactions = Vec::new();
            for reaction in &info.reactions {
                let Some(key) = reaction.key.as_option() else {
                    continue;
                };
                let who = if key.from_me == Some(true) {
                    ME.to_owned()
                } else {
                    let jid = key.participant.as_deref().or(key.remote_jid.as_deref());
                    match jid.and_then(|j| j.parse::<Jid>().ok()) {
                        Some(jid) => canonical(client, &jid, None).await,
                        None => chat.clone(),
                    }
                };
                reactions.push((who, reaction.text.clone().unwrap_or_default()));
            }
            let raw = body.encode_to_vec();
            messages.push((message, info.push_name.clone(), raw, reactions));
        }

        lock(store).batch(|store| {
            store.merge_chat(&jid.to_non_ad_string(), &chat)?;
            store.ensure_chat(&chat)?;
            if let Some(pinned) = conversation.pinned {
                store.set_pinned(&chat, pinned > 0)?;
            }
            if let Some(archived) = conversation.archived {
                store.set_archived(&chat, archived)?;
            }
            if let Some(end) = conversation.mute_end_time {
                let end = if end == 0 { 0 } else { mute_end(end as i64) };
                store.set_muted_until(&chat, end)?;
            }
            if let Some(name) = conversation.name.as_deref().filter(|n| !n.is_empty()) {
                if is_group(&chat) {
                    store.set_subject(&chat, name)?;
                } else {
                    store.set_contact(&chat, name, NameSource::Contact)?;
                }
            }
            for (message, push_name, raw, reactions) in &messages {
                if let Some(name) = push_name.as_deref().filter(|_| !message.from_me) {
                    store.set_contact(&message.sender, name, NameSource::Push)?;
                }
                if store.insert(message)? {
                    store.set_raw(&chat, &message.id, raw)?;
                }
                for (who, emoji) in reactions {
                    store.set_reaction(&chat, &message.id, who, emoji)?;
                }
            }
            if let Some(unread) = conversation.unread_count {
                store.set_unread(&chat, unread)?;
            }
            Ok(())
        })?;
        notify(Update::Changed);
    }

    let rest = stream.remainder()?;
    for push in &rest.pushnames {
        if let (Some(id), Some(name)) = (push.id.as_deref(), push.pushname.as_deref())
            && let Ok(jid) = id.parse::<Jid>()
        {
            let id = canonical(client, &jid, None).await;
            lock(store).set_contact(&id, name, NameSource::Push)?;
        }
    }
    Ok(())
}

fn history_status(from_me: bool, status: Option<wa::web_message_info::Status>) -> Status {
    use wa::web_message_info::Status as Remote;
    match status {
        _ if !from_me => Status::Delivered,
        Some(Remote::ERROR) => Status::Failed,
        Some(Remote::DELIVERY_ACK) => Status::Delivered,
        Some(Remote::READ | Remote::PLAYED) => Status::Read,
        _ => Status::Sent,
    }
}
