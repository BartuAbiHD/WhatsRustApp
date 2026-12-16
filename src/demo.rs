//! Sample data for `--demo`: nothing is read from or sent to an account.

use std::path::Path;

use anyhow::Result;

use crate::i18n::t;

use crate::{
    crypto::Cipher,
    media,
    model::{Attachment, GroupInfo, Kind, ME, MUTE_FOREVER, Member, Message, Quote, Status},
    store::{NameSource, Store},
};

pub fn store(media_dir: &Path) -> Result<Store> {
    let mut store = Store::in_memory(Cipher::new(&rand::random()))?;
    let now = chrono::Utc::now().timestamp();
    let team = "120000000000000000@g.us";
    store.batch(|store| {
        // A long group chat to exercise scrolling.
        store.set_subject(team, "Demo group (10,000 messages)")?;
        let members = ["900000000001@s.whatsapp.net", "900000000002@s.whatsapp.net"];
        store.set_contact(members[0], "Ayşe Örnek", NameSource::Contact)?;
        store.set_contact(members[1], "Deniz Deneme", NameSource::Contact)?;
        for index in 0..10_000_i64 {
            let from_me = index % 3 == 0;
            let text = match index % 4 {
                0 => format!("Mesaj {index}: şçğıöü İĞ"),
                1 => format!("Message {index} ✓"),
                2 => format!("Message {index} is long enough to wrap onto more than one line, so row heights differ. ").repeat(2),
                _ => format!("Line one of {index}\nLine two"),
            };
            store.insert(&Message {
                id: index.to_string(),
                chat: team.into(),
                sender: members[(index % 2) as usize].into(),
                sender_name: String::new(),
                from_me,
                timestamp: now - (10_000 - index) * 60,
                text,
                status: if from_me { Status::Read } else { Status::Delivered },
                ..Message::default()
            })?;
        }
        store.set_unread(team, 2)?;
        store.set_pinned(team, true)?;
        showcase(store, media_dir, team, members[0], now)?;
        for (index, name) in ["Ece Sample", "Can Example"].iter().enumerate() {
            let chat = format!("90000000001{index}@s.whatsapp.net");
            store.set_contact(&chat, name, NameSource::Contact)?;
            store.insert(&Message {
                id: "1".into(),
                chat: chat.clone(),
                sender: chat,
                sender_name: String::new(),
                from_me: index == 1,
                timestamp: now - 90_000 * (index as i64 + 1),
                text: "See you tomorrow".into(),
                status: Status::Delivered,
                ..Message::default()
            })?;
        }
        store.set_muted_until("900000000010@s.whatsapp.net", MUTE_FOREVER)?;
        store.set_archived("900000000011@s.whatsapp.net", true)?;
        Ok(())
    })?;
    Ok(store)
}

/// Two seconds of a quiet 440 Hz tone as a WAV file.
fn tone() -> Vec<u8> {
    const RATE: u32 = 8000;
    let samples: Vec<u8> = (0..RATE * 2)
        .flat_map(|i| {
            let phase = i as f32 * 440.0 * std::f32::consts::TAU / RATE as f32;
            ((phase.sin() * 3000.0) as i16).to_le_bytes()
        })
        .collect();
    let length = samples.len() as u32;
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + length).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes()); // PCM
    wav.extend(1u16.to_le_bytes()); // mono
    wav.extend(RATE.to_le_bytes());
    wav.extend((RATE * 2).to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend(length.to_le_bytes());
    wav.extend(samples);
    wav
}

/// Sample details for the group panel.
pub fn group(chat: &str) -> GroupInfo {
    let member = |id: &str, name: &str, admin: bool, me: bool| Member {
        id: id.into(),
        name: name.into(),
        admin,
        me,
    };
    GroupInfo {
        chat: chat.into(),
        subject: "Demo group (10,000 messages)".into(),
        description: "Sample data. Nothing here is real.".into(),
        members: vec![
            member("900000000000@s.whatsapp.net", t("You"), true, true),
            member("900000000001@s.whatsapp.net", "Ayşe Örnek", true, false),
            member("900000000002@s.whatsapp.net", "Deniz Deneme", false, false),
        ],
        am_admin: true,
    }
}

/// One of each new message type at the end of the group.
fn showcase(store: &Store, media_dir: &Path, chat: &str, sender: &str, now: i64) -> Result<()> {
    let message = |id: &str, from_me: bool, text: &str| Message {
        id: id.into(),
        chat: chat.into(),
        sender: sender.into(),
        from_me,
        timestamp: now,
        text: text.into(),
        status: Status::Delivered,
        ..Message::default()
    };
    let photo = Attachment {
        kind: Kind::Image,
        ext: "png".into(),
        ..Attachment::default()
    };
    std::fs::create_dir_all(media_dir)?;
    let picture = image::RgbaImage::from_fn(280, 180, |x, y| {
        image::Rgba([(x % 256) as u8, (y % 256) as u8, 160, 255])
    });
    picture.save(media::cache_path(media_dir, chat, "photo", &photo))?;
    store.insert(&Message {
        attachment: photo,
        ..message("photo", false, "A photo with a caption")
    })?;
    store.insert(&Message {
        attachment: Attachment {
            kind: Kind::Document,
            detail: "report.pdf".into(),
            ext: "pdf".into(),
        },
        ..message("document", false, "")
    })?;
    store.insert(&Message {
        quote: Some(Quote {
            sender: sender.into(),
            author: String::new(),
            text: "A photo with a caption".into(),
        }),
        ..message("reply", true, "A reply that quotes the photo")
    })?;
    store.edit(
        chat,
        "reply",
        true,
        ME,
        "An edited reply that quotes the photo",
    )?;
    store.set_reaction(chat, "reply", sender, "👍")?;
    store.set_reaction(chat, "reply", ME, "😂")?;
    let voice = Attachment {
        kind: Kind::Voice,
        detail: "0:02".into(),
        ext: "wav".into(),
    };
    std::fs::write(media::cache_path(media_dir, chat, "voice", &voice), tone())?;
    store.insert(&Message {
        attachment: voice,
        ..message("voice", false, "")
    })?;
    store.insert(&message("gone", false, "secret"))?;
    store.delete_for_everyone(chat, "gone", None)?;
    Ok(())
}
