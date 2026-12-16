//! Groups, chat list actions and presence.

use anyhow::{Result, anyhow, bail};
use whatsapp_rust::{GroupSubject, prelude::*, wacore_binary::JidExt};

use super::{SharedStore, ingest::canonical, lock};
use crate::i18n::t;
use crate::model::{GroupInfo, MUTE_FOREVER, Member};

pub enum GroupAction {
    Rename(String),
    /// Phone number, digits only.
    Add(String),
    Remove(String),
    SetAdmin(String, bool),
    Leave,
}

fn jid(id: &str) -> Result<Jid> {
    id.parse().map_err(|_| anyhow!("invalid id"))
}

fn is_me(client: &Client, jids: &[Option<&Jid>]) -> bool {
    let own = [client.pn(), client.lid()];
    jids.iter()
        .flatten()
        .any(|jid| own.iter().flatten().any(|own| own.user == jid.user))
}

pub async fn group_info(client: &Client, store: &SharedStore, chat: &str) -> Result<GroupInfo> {
    let group = jid(chat)?;
    if !group.is_group() {
        bail!("not a group");
    }
    let metadata = client.groups().fetch_metadata(&group).await?;
    let subject = metadata.subject.clone().unwrap_or_default();
    let mut members = Vec::with_capacity(metadata.participants.len());
    for participant in &metadata.participants {
        let me = is_me(
            client,
            &[
                Some(&participant.jid),
                participant.phone_number.as_ref(),
                participant.lid.as_ref(),
            ],
        );
        let known = canonical(client, &participant.jid, participant.phone_number.as_ref()).await;
        let name = if me {
            t("You").to_owned()
        } else {
            lock(store).display_name(&known)?
        };
        members.push(Member {
            id: participant.jid.to_non_ad_string(),
            name,
            admin: participant.is_admin(),
            me,
        });
    }
    members.sort_by_cached_key(|m| (!m.me, !m.admin, m.name.to_lowercase()));
    if !subject.is_empty() {
        lock(store).set_subject(chat, &subject)?;
    }
    Ok(GroupInfo {
        chat: chat.to_owned(),
        am_admin: members.iter().any(|m| m.me && m.admin),
        subject,
        description: metadata.description.unwrap_or_default(),
        members,
    })
}

pub async fn group_action(client: &Client, chat: &str, action: GroupAction) -> Result<()> {
    let group = jid(chat)?;
    let groups = client.groups();
    let responses = match action {
        GroupAction::Rename(name) => {
            groups.set_subject(&group, GroupSubject::new(name)?).await?;
            return Ok(());
        }
        GroupAction::Leave => {
            groups.leave(&group).await?;
            return Ok(());
        }
        GroupAction::Add(phone) => groups.add_participants(&group, &[Jid::pn(phone)]).await?,
        GroupAction::Remove(id) => groups.remove_participants(&group, &[jid(&id)?]).await?,
        GroupAction::SetAdmin(id, true) => {
            groups.promote_participants(&group, &[jid(&id)?]).await?
        }
        GroupAction::SetAdmin(id, false) => {
            groups.demote_participants(&group, &[jid(&id)?]).await?
        }
    };
    // The request succeeds as a whole even when the server refuses a participant.
    if let Some(refused) = responses
        .iter()
        .find(|r| r.status.as_deref().is_some_and(|status| status != "200"))
    {
        let code = refused.status.as_deref().unwrap_or("?");
        bail!(
            "{}",
            t("the server refused the change (code {code}); privacy settings may prevent adding")
                .replace("{code}", code)
        );
    }
    Ok(())
}

pub async fn pin(client: &Client, store: &SharedStore, chat: &str, on: bool) -> Result<()> {
    let target = jid(chat)?;
    if on {
        client.chat_actions().pin_chat(&target).await?;
    } else {
        client.chat_actions().unpin_chat(&target).await?;
    }
    lock(store).set_pinned(chat, on)
}

pub async fn archive(client: &Client, store: &SharedStore, chat: &str, on: bool) -> Result<()> {
    let target = jid(chat)?;
    if on {
        client.chat_actions().archive_chat(&target, None).await?;
    } else {
        client.chat_actions().unarchive_chat(&target, None).await?;
    }
    lock(store).set_archived(chat, on)
}

/// `until`: Unix seconds, [`MUTE_FOREVER`], or 0 to unmute.
pub async fn mute(client: &Client, store: &SharedStore, chat: &str, until: i64) -> Result<()> {
    let target = jid(chat)?;
    let actions = client.chat_actions();
    match until {
        0 => actions.unmute_chat(&target).await?,
        MUTE_FOREVER => actions.mute_chat(&target).await?,
        seconds => actions.mute_chat_until(&target, seconds * 1000).await?,
    }
    lock(store).set_muted_until(chat, until)
}

pub async fn typing(client: &Client, chat: &str, active: bool) -> Result<()> {
    let target = jid(chat)?;
    if active {
        client.chatstate().send_composing(&target).await?;
    } else {
        client.chatstate().send_paused(&target).await?;
    }
    Ok(())
}

/// Whether we appear online. Contacts' presence is only delivered while we do.
pub async fn available(client: &Client, online: bool) -> Result<()> {
    if online {
        client.presence().set_available().await?;
    } else {
        client.presence().set_unavailable().await?;
    }
    Ok(())
}

pub async fn watch(client: &Client, chat: &str) -> Result<()> {
    client.presence().subscribe(jid(chat)?).await?;
    Ok(())
}
