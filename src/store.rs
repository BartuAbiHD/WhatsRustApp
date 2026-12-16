//! Local chat history (SQLite). Names and message bodies are encrypted.

use std::{collections::HashMap, path::Path};

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};

use crate::{
    crypto::Cipher,
    i18n::t,
    model::{Attachment, Chat, Hit, Kind, ME, MUTE_FOREVER, Message, Quote, Status, fallback_name},
};

/// Where a contact name came from; a higher rank wins.
#[derive(Clone, Copy)]
pub enum NameSource {
    Push = 1,
    Contact = 2,
}

/// Columns added for media, quotes and message actions.
const MIGRATION_1: &str = "
ALTER TABLE messages ADD COLUMN kind INTEGER NOT NULL DEFAULT 0;
ALTER TABLE messages ADD COLUMN detail BLOB;
ALTER TABLE messages ADD COLUMN ext TEXT NOT NULL DEFAULT '';
ALTER TABLE messages ADD COLUMN quote_sender TEXT;
ALTER TABLE messages ADD COLUMN quote_text BLOB;
ALTER TABLE messages ADD COLUMN edited INTEGER NOT NULL DEFAULT 0;
ALTER TABLE messages ADD COLUMN deleted INTEGER NOT NULL DEFAULT 0;
ALTER TABLE messages ADD COLUMN raw BLOB;
CREATE TABLE reactions(
    chat TEXT NOT NULL, message TEXT NOT NULL, sender TEXT NOT NULL, emoji BLOB NOT NULL,
    PRIMARY KEY(chat, message, sender));
PRAGMA user_version=1;
";

const MIGRATION_2: &str = "
ALTER TABLE chats ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;
ALTER TABLE chats ADD COLUMN archived INTEGER NOT NULL DEFAULT 0;
ALTER TABLE chats ADD COLUMN muted_until INTEGER NOT NULL DEFAULT 0;
PRAGMA user_version=2;
";

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS chats(
    id TEXT PRIMARY KEY, subject BLOB, timestamp INTEGER NOT NULL DEFAULT 0,
    unread INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS messages(
    chat TEXT NOT NULL, id TEXT NOT NULL, sender TEXT NOT NULL, from_me INTEGER NOT NULL,
    timestamp INTEGER NOT NULL, body BLOB NOT NULL, status INTEGER NOT NULL,
    PRIMARY KEY(chat, id));
CREATE INDEX IF NOT EXISTS messages_by_time ON messages(chat, timestamp);
CREATE TABLE IF NOT EXISTS contacts(id TEXT PRIMARY KEY, name BLOB NOT NULL, rank INTEGER NOT NULL);
";

pub struct Store {
    db: Connection,
    cipher: Cipher,
}

impl Store {
    pub fn open(path: &Path, cipher: Cipher) -> Result<Self> {
        Self::init(Connection::open(path)?, cipher)
    }

    pub fn in_memory(cipher: Cipher) -> Result<Self> {
        Self::init(Connection::open_in_memory()?, cipher)
    }

    fn init(db: Connection, cipher: Cipher) -> Result<Self> {
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA secure_delete=ON;")?;
        db.execute_batch(SCHEMA)?;
        let version: i64 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if version < 1 {
            db.execute_batch(&format!("BEGIN;{MIGRATION_1}COMMIT;"))?;
        }
        if version < 2 {
            db.execute_batch(&format!("BEGIN;{MIGRATION_2}COMMIT;"))?;
        }
        Ok(Self { db, cipher })
    }

    /// Runs `work` in one transaction (used for history sync).
    pub fn batch<T>(&mut self, work: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        self.db.execute_batch("BEGIN")?;
        match work(self) {
            Ok(value) => {
                self.db.execute_batch("COMMIT")?;
                Ok(value)
            }
            Err(error) => {
                self.db.execute_batch("ROLLBACK")?;
                Err(error)
            }
        }
    }

    pub fn ensure_chat(&self, chat: &str) -> Result<()> {
        self.db
            .execute("INSERT OR IGNORE INTO chats(id) VALUES(?1)", [chat])?;
        Ok(())
    }

    /// Returns `false` when the message was already stored.
    pub fn insert(&self, message: &Message) -> Result<bool> {
        self.ensure_chat(&message.chat)?;
        let added = self.db.execute(
            "INSERT OR IGNORE INTO messages(chat,id,sender,from_me,timestamp,body,status,
                kind,detail,ext,quote_sender,quote_text)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
            params![
                message.chat,
                message.id,
                message.sender,
                message.from_me,
                message.timestamp,
                self.cipher.seal("body", &message.text)?,
                message.status as i64,
                message.attachment.kind as i64,
                self.cipher.seal("detail", &message.attachment.detail)?,
                message.attachment.ext,
                message.quote.as_ref().map(|q| q.sender.as_str()),
                message
                    .quote
                    .as_ref()
                    .map(|q| self.cipher.seal("quote", &q.text))
                    .transpose()?,
            ],
        )? > 0;
        if added {
            self.touch(&message.chat, message.timestamp)?;
        }
        Ok(added)
    }

    /// Keeps the protocol message so it can be downloaded, quoted or forwarded later.
    pub fn set_raw(&self, chat: &str, id: &str, raw: &[u8]) -> Result<()> {
        self.db.execute(
            "UPDATE messages SET raw=?3 WHERE chat=?1 AND id=?2 AND deleted=0",
            params![chat, id, self.cipher.seal_bytes("raw", raw)?],
        )?;
        Ok(())
    }

    pub fn raw(&self, chat: &str, id: &str) -> Result<Option<Vec<u8>>> {
        let sealed: Option<Option<Vec<u8>>> = self
            .db
            .query_row(
                "SELECT raw FROM messages WHERE chat=?1 AND id=?2",
                [chat, id],
                |row| row.get(0),
            )
            .optional()?;
        sealed
            .flatten()
            .map(|data| self.cipher.open_bytes("raw", &data))
            .transpose()
    }

    /// Changes the text of a message. Unless `by_me`, only its original sender may do so.
    pub fn edit(&self, chat: &str, id: &str, by_me: bool, by: &str, text: &str) -> Result<bool> {
        let changed = self.db.execute(
            "UPDATE messages SET body=?5, edited=1
             WHERE chat=?1 AND id=?2 AND from_me=?3 AND (?3 OR sender=?4) AND deleted=0",
            params![chat, id, by_me, by, self.cipher.seal("body", text)?],
        )?;
        Ok(changed > 0)
    }

    /// Marks a message as deleted for everyone and drops its content. `by` is `None` for a
    /// group admin, otherwise the `(from_me, sender)` that must match the message.
    pub fn delete_for_everyone(
        &self,
        chat: &str,
        id: &str,
        by: Option<(bool, &str)>,
    ) -> Result<bool> {
        let (admin, by_me, sender) = match by {
            Some((by_me, sender)) => (false, by_me, sender),
            None => (true, false, ""),
        };
        let changed = self.db.execute(
            "UPDATE messages SET deleted=1, body=?6, kind=0, detail=NULL, quote_sender=NULL,
                quote_text=NULL, raw=NULL
             WHERE chat=?1 AND id=?2 AND (?3 OR (from_me=?4 AND (?4 OR sender=?5)))",
            params![
                chat,
                id,
                admin,
                by_me,
                sender,
                self.cipher.seal("body", "")?
            ],
        )?;
        if changed > 0 {
            self.delete_reactions(chat, id)?;
        }
        Ok(changed > 0)
    }

    /// Removes a message from this computer only.
    pub fn delete_local(&self, chat: &str, id: &str) -> Result<()> {
        self.db
            .execute("DELETE FROM messages WHERE chat=?1 AND id=?2", [chat, id])?;
        self.delete_reactions(chat, id)
    }

    fn delete_reactions(&self, chat: &str, id: &str) -> Result<()> {
        self.db.execute(
            "DELETE FROM reactions WHERE chat=?1 AND message=?2",
            [chat, id],
        )?;
        Ok(())
    }

    /// One reaction per sender; an empty emoji removes it.
    pub fn set_reaction(&self, chat: &str, id: &str, sender: &str, emoji: &str) -> Result<()> {
        if emoji.is_empty() {
            self.db.execute(
                "DELETE FROM reactions WHERE chat=?1 AND message=?2 AND sender=?3",
                [chat, id, sender],
            )?;
        } else {
            self.db.execute(
                "INSERT OR REPLACE INTO reactions VALUES(?1,?2,?3,?4)",
                params![chat, id, sender, self.cipher.seal("emoji", emoji)?],
            )?;
        }
        Ok(())
    }

    fn reactions(&self, chat: &str) -> Result<HashMap<String, Vec<(String, u32)>>> {
        let mut query = self
            .db
            .prepare_cached("SELECT message, emoji FROM reactions WHERE chat=?1 ORDER BY rowid")?;
        let rows = query.query_map([chat], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
        })?;
        let mut all: HashMap<String, Vec<(String, u32)>> = HashMap::new();
        for row in rows {
            let (message, data) = row?;
            let emoji = self.cipher.open_text("emoji", &data)?;
            let counts = all.entry(message).or_default();
            match counts.iter_mut().find(|(known, _)| *known == emoji) {
                Some((_, count)) => *count += 1,
                None => counts.push((emoji, 1)),
            }
        }
        Ok(all)
    }

    pub fn touch(&self, chat: &str, timestamp: i64) -> Result<()> {
        self.db.execute(
            "UPDATE chats SET timestamp=max(timestamp,?2) WHERE id=?1",
            params![chat, timestamp],
        )?;
        Ok(())
    }

    pub fn set_status(&self, chat: &str, id: &str, status: Status) -> Result<()> {
        self.db.execute(
            "UPDATE messages SET status=?3 WHERE chat=?1 AND id=?2 AND from_me=1 AND status<?3",
            params![chat, id, status as i64],
        )?;
        Ok(())
    }

    /// Replaces the temporary id of an outgoing message once the server accepted it.
    pub fn confirm_sent(&self, chat: &str, local_id: &str, id: &str) -> Result<()> {
        self.db.execute(
            "UPDATE OR REPLACE messages SET id=?3, status=max(status,?4) WHERE chat=?1 AND id=?2",
            params![chat, local_id, id, Status::Sent as i64],
        )?;
        Ok(())
    }

    pub fn mark_failed(&self, chat: &str, id: &str) -> Result<()> {
        self.db.execute(
            "UPDATE messages SET status=0 WHERE chat=?1 AND id=?2",
            params![chat, id],
        )?;
        Ok(())
    }

    /// Anything still pending at startup was never confirmed.
    pub fn fail_pending(&self) -> Result<()> {
        self.db.execute(
            "UPDATE messages SET status=0 WHERE from_me=1 AND status=1",
            [],
        )?;
        Ok(())
    }

    pub fn set_unread(&self, chat: &str, unread: u32) -> Result<()> {
        self.db.execute(
            "UPDATE chats SET unread=?2 WHERE id=?1",
            params![chat, unread],
        )?;
        Ok(())
    }

    pub fn add_unread(&self, chat: &str) -> Result<()> {
        self.db
            .execute("UPDATE chats SET unread=unread+1 WHERE id=?1", [chat])?;
        Ok(())
    }

    pub fn set_subject(&self, chat: &str, subject: &str) -> Result<()> {
        self.ensure_chat(chat)?;
        self.db.execute(
            "UPDATE chats SET subject=?2 WHERE id=?1",
            params![chat, self.cipher.seal("subject", subject)?],
        )?;
        Ok(())
    }

    pub fn has_subject(&self, chat: &str) -> Result<bool> {
        Ok(self
            .db
            .query_row(
                "SELECT subject IS NOT NULL FROM chats WHERE id=?1",
                [chat],
                |row| row.get(0),
            )
            .optional()?
            .unwrap_or(false))
    }

    pub fn set_contact(&self, id: &str, name: &str, source: NameSource) -> Result<()> {
        if name.trim().is_empty() {
            return Ok(());
        }
        self.db.execute(
            "INSERT INTO contacts VALUES(?1,?2,?3) ON CONFLICT(id)
             DO UPDATE SET name=excluded.name, rank=excluded.rank WHERE excluded.rank>=rank",
            params![id, self.cipher.seal("contact", name)?, source as i64],
        )?;
        Ok(())
    }

    /// Moves a chat stored under a temporary identity (LID) to its phone number id.
    pub fn merge_chat(&self, from: &str, to: &str) -> Result<()> {
        let known: bool = self.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM chats WHERE id=?1)",
            [from],
            |row| row.get(0),
        )?;
        if from == to || !known {
            return Ok(());
        }
        self.ensure_chat(to)?;
        self.db.execute(
            "UPDATE chats SET
                timestamp=max(timestamp,(SELECT timestamp FROM chats WHERE id=?1)),
                unread=unread+(SELECT unread FROM chats WHERE id=?1)
             WHERE id=?2",
            params![from, to],
        )?;
        self.db.execute(
            "UPDATE OR IGNORE messages SET chat=?2 WHERE chat=?1",
            params![from, to],
        )?;
        self.db
            .execute("DELETE FROM messages WHERE chat=?1", [from])?;
        self.db.execute(
            "UPDATE OR IGNORE reactions SET chat=?2 WHERE chat=?1",
            params![from, to],
        )?;
        self.db
            .execute("DELETE FROM reactions WHERE chat=?1", [from])?;
        self.db.execute("DELETE FROM chats WHERE id=?1", [from])?;
        Ok(())
    }

    fn contact_name(&self, id: &str) -> Result<Option<String>> {
        let sealed: Option<Vec<u8>> = self
            .db
            .query_row("SELECT name FROM contacts WHERE id=?1", [id], |row| {
                row.get(0)
            })
            .optional()?;
        sealed
            .map(|data| self.cipher.open_text("contact", &data))
            .transpose()
    }

    pub fn set_pinned(&self, chat: &str, pinned: bool) -> Result<()> {
        self.set_flag("pinned", chat, i64::from(pinned))
    }

    pub fn set_archived(&self, chat: &str, archived: bool) -> Result<()> {
        self.set_flag("archived", chat, i64::from(archived))
    }

    /// Unix seconds, [`MUTE_FOREVER`], or 0 to unmute.
    pub fn set_muted_until(&self, chat: &str, until: i64) -> Result<()> {
        self.set_flag("muted_until", chat, until)
    }

    fn set_flag(&self, column: &'static str, chat: &str, value: i64) -> Result<()> {
        self.ensure_chat(chat)?;
        self.db.execute(
            &format!("UPDATE chats SET {column}=?2 WHERE id=?1"),
            params![chat, value],
        )?;
        Ok(())
    }

    /// `(display name, muted)`.
    pub fn chat_summary(&self, chat: &str) -> Result<(String, bool)> {
        let row: Option<(Option<Vec<u8>>, i64)> = self
            .db
            .query_row(
                "SELECT subject, muted_until FROM chats WHERE id=?1",
                [chat],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let (subject, until) = row.unwrap_or((None, 0));
        let name = match subject {
            Some(data) => self.cipher.open_text("subject", &data)?,
            None => self.display_name(chat)?,
        };
        Ok((name, is_muted(until)))
    }

    /// Newest matches first. Content is encrypted, so every message is decrypted and compared.
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<Hit>> {
        let needle = fold(query);
        let mut hits = Vec::new();
        if needle.is_empty() {
            return Ok(hits);
        }
        let mut statement = self.db.prepare(
            "SELECT chat, id, timestamp, body FROM messages WHERE deleted=0
             ORDER BY timestamp DESC, rowid DESC",
        )?;
        let mut rows = statement.query([])?;
        let mut names = HashMap::<String, String>::new();
        while let Some(row) = rows.next()? {
            let text = self.cipher.open_text("body", &row.get::<_, Vec<u8>>(3)?)?;
            if !fold(&text).contains(&needle) {
                continue;
            }
            let chat: String = row.get(0)?;
            if !names.contains_key(&chat) {
                names.insert(chat.clone(), self.chat_summary(&chat)?.0);
            }
            hits.push(Hit {
                chat_name: names[&chat].clone(),
                chat,
                id: row.get(1)?,
                timestamp: row.get(2)?,
                text,
            });
            if hits.len() == limit {
                break;
            }
        }
        Ok(hits)
    }

    /// Whether the only name we have is the one the person chose themselves.
    fn is_push_name(&self, id: &str) -> Result<bool> {
        let rank: Option<i64> = self
            .db
            .query_row("SELECT rank FROM contacts WHERE id=?1", [id], |row| {
                row.get(0)
            })
            .optional()?;
        Ok(rank == Some(NameSource::Push as i64))
    }

    pub fn display_name(&self, id: &str) -> Result<String> {
        Ok(self.contact_name(id)?.unwrap_or_else(|| fallback_name(id)))
    }

    /// Chats with at least one message, newest first.
    pub fn chats(&self) -> Result<Vec<Chat>> {
        let mut query = self.db.prepare_cached(
            "SELECT c.id, c.subject, c.timestamp, c.unread,
                m.body, m.kind, m.deleted, c.pinned, c.archived, c.muted_until
             FROM chats c LEFT JOIN messages m ON m.rowid=(
                SELECT rowid FROM messages WHERE chat=c.id
                ORDER BY timestamp DESC, rowid DESC LIMIT 1)
             ORDER BY c.pinned DESC, c.timestamp DESC",
        )?;
        let rows = query.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<Vec<u8>>>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, u32>(3)?,
                row.get::<_, Option<Vec<u8>>>(4)?,
                row.get::<_, Option<i64>>(5)?,
                row.get::<_, Option<bool>>(6)?,
                (
                    row.get::<_, bool>(7)?,
                    row.get::<_, bool>(8)?,
                    row.get::<_, i64>(9)?,
                ),
            ))
        })?;
        let mut chats = Vec::new();
        for row in rows {
            let (id, subject, timestamp, unread, body, kind, deleted, flags) = row?;
            let (pinned, archived, muted_until) = flags;
            let Some(body) = body else { continue };
            let name = match subject {
                Some(data) => self.cipher.open_text("subject", &data)?,
                None => self.display_name(&id)?,
            };
            let mut preview = self.cipher.open_text("body", &body)?;
            let kind = Kind::from_db(kind.unwrap_or(0));
            if deleted == Some(true) {
                preview = t("This message was deleted").to_owned();
            } else if kind != Kind::Text {
                preview = format!("[{}] {preview}", kind.label());
            }
            chats.push(Chat {
                name,
                preview: preview.lines().next().unwrap_or_default().to_owned(),
                id,
                timestamp,
                unread,
                pinned,
                archived,
                muted: is_muted(muted_until),
            });
        }
        Ok(chats)
    }

    /// All messages of a chat, oldest first.
    pub fn messages(&self, chat: &str) -> Result<Vec<Message>> {
        let mut query = self.db.prepare_cached(
            "SELECT id, sender, from_me, timestamp, body, status, kind, detail, ext,
                quote_sender, quote_text, edited, deleted
             FROM messages
             WHERE chat=?1 ORDER BY timestamp, rowid",
        )?;
        let rows = query.query_map([chat], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, bool>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, Vec<u8>>(4)?,
                row.get::<_, i64>(5)?,
                (
                    row.get::<_, i64>(6)?,
                    row.get::<_, Option<Vec<u8>>>(7)?,
                    row.get::<_, String>(8)?,
                    row.get::<_, Option<String>>(9)?,
                    row.get::<_, Option<Vec<u8>>>(10)?,
                    row.get::<_, bool>(11)?,
                    row.get::<_, bool>(12)?,
                ),
            ))
        })?;
        let mut reactions = self.reactions(chat)?;
        let mut names = HashMap::new();
        let mut messages = Vec::new();
        for row in rows {
            let (id, sender, from_me, timestamp, body, status, extra) = row?;
            let (kind, detail, ext, quote_sender, quote_text, edited, deleted) = extra;
            let quote = match (quote_sender, quote_text) {
                (Some(sender), Some(text)) => Some(Quote {
                    author: if sender == ME {
                        t("You").to_owned()
                    } else {
                        self.display_name(&sender)?
                    },
                    text: self.cipher.open_text("quote", &text)?,
                    sender,
                }),
                _ => None,
            };
            let attachment = Attachment {
                kind: Kind::from_db(kind),
                detail: match detail {
                    Some(data) => self.cipher.open_text("detail", &data)?,
                    None => String::new(),
                },
                ext,
            };
            let sender_name = if from_me || sender == chat {
                String::new()
            } else {
                if !names.contains_key(&sender) {
                    let mut name = self.display_name(&sender)?;
                    if self.is_push_name(&sender)? {
                        name = format!("~ {name}");
                    }
                    names.insert(sender.clone(), name);
                }
                names[&sender].clone()
            };
            messages.push(Message {
                attachment,
                quote,
                reactions: reactions.remove(&id).unwrap_or_default(),
                edited,
                deleted,
                id,
                chat: chat.to_owned(),
                sender,
                sender_name,
                from_me,
                timestamp,
                text: self.cipher.open_text("body", &body)?,
                status: Status::from_db(status),
            });
        }
        Ok(messages)
    }

    /// The newest `count` incoming messages as `(sender, id)`, for read receipts.
    pub fn latest_incoming(&self, chat: &str, count: u32) -> Result<Vec<(String, String)>> {
        let mut query = self.db.prepare_cached(
            "SELECT sender, id FROM messages WHERE chat=?1 AND from_me=0
             ORDER BY timestamp DESC, rowid DESC LIMIT ?2",
        )?;
        let rows = query.query_map(params![chat, count], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Removes all local history.
    pub fn wipe(&self) -> Result<()> {
        self.db.execute_batch(
            "DELETE FROM messages; DELETE FROM reactions; DELETE FROM chats; DELETE FROM contacts; VACUUM;",
        )?;
        Ok(())
    }
}

fn is_muted(until: i64) -> bool {
    until == MUTE_FOREVER || until > chrono::Utc::now().timestamp()
}

/// Case folding that also treats the Turkish dotted and dotless i alike.
pub fn fold(text: &str) -> String {
    text.trim()
        .chars()
        .flat_map(|c| match c {
            'İ' | 'I' | 'ı' => 'i'.to_lowercase(),
            other => other.to_lowercase(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHAT: &str = "905550000000@s.whatsapp.net";

    fn store() -> Store {
        Store::in_memory(Cipher::new(&[1; 32])).unwrap()
    }

    fn message(chat: &str, id: &str, from_me: bool, timestamp: i64) -> Message {
        Message {
            id: id.into(),
            chat: chat.into(),
            sender: chat.into(),
            sender_name: String::new(),
            from_me,
            timestamp,
            text: format!("text {id}"),
            status: Status::Pending,
            ..Message::default()
        }
    }

    #[test]
    fn insert_is_idempotent_and_ordered() {
        let store = store();
        assert!(store.insert(&message(CHAT, "b", false, 20)).unwrap());
        assert!(store.insert(&message(CHAT, "a", false, 10)).unwrap());
        assert!(!store.insert(&message(CHAT, "a", false, 10)).unwrap());
        let ids: Vec<_> = store
            .messages(CHAT)
            .unwrap()
            .into_iter()
            .map(|m| m.id)
            .collect();
        assert_eq!(ids, ["a", "b"]);
        let chats = store.chats().unwrap();
        assert_eq!(chats[0].preview, "text b");
        assert_eq!(chats[0].name, "+905550000000");
    }

    #[test]
    fn status_never_goes_back() {
        let store = store();
        store.insert(&message(CHAT, "local-1", true, 1)).unwrap();
        store.confirm_sent(CHAT, "local-1", "real").unwrap();
        store.set_status(CHAT, "real", Status::Read).unwrap();
        store.set_status(CHAT, "real", Status::Delivered).unwrap();
        assert_eq!(store.messages(CHAT).unwrap()[0].status, Status::Read);
    }

    #[test]
    fn contact_name_beats_push_name() {
        let store = store();
        store.insert(&message(CHAT, "a", false, 1)).unwrap();
        store
            .set_contact(CHAT, "Saved", NameSource::Contact)
            .unwrap();
        store.set_contact(CHAT, "Push", NameSource::Push).unwrap();
        assert_eq!(store.chats().unwrap()[0].name, "Saved");
    }

    #[test]
    fn merges_lid_chat_into_phone_chat() {
        let store = store();
        store.insert(&message("1@lid", "a", false, 5)).unwrap();
        store.add_unread("1@lid").unwrap();
        store.merge_chat("1@lid", CHAT).unwrap();
        let chats = store.chats().unwrap();
        assert_eq!(chats.len(), 1);
        assert_eq!((chats[0].id.as_str(), chats[0].unread), (CHAT, 1));
    }

    #[test]
    fn only_the_sender_can_edit_or_delete() {
        let store = store();
        store.insert(&message(CHAT, "a", false, 1)).unwrap();
        assert!(!store.edit(CHAT, "a", false, "someone@else", "x").unwrap());
        assert!(!store.edit(CHAT, "a", true, ME, "x").unwrap());
        assert!(store.edit(CHAT, "a", false, CHAT, "new").unwrap());
        let stranger = Some((false, "someone@else"));
        assert!(!store.delete_for_everyone(CHAT, "a", stranger).unwrap());
        let author = Some((false, CHAT));
        assert!(store.delete_for_everyone(CHAT, "a", author).unwrap());
        let messages = store.messages(CHAT).unwrap();
        assert!(messages[0].deleted && messages[0].text.is_empty());
    }

    #[test]
    fn one_reaction_per_sender() {
        let store = store();
        store.insert(&message(CHAT, "a", false, 1)).unwrap();
        store.set_reaction(CHAT, "a", ME, "+").unwrap();
        store.set_reaction(CHAT, "a", CHAT, "+").unwrap();
        store.set_reaction(CHAT, "a", ME, "-").unwrap();
        assert_eq!(store.messages(CHAT).unwrap()[0].reactions.len(), 2);
        store.set_reaction(CHAT, "a", ME, "").unwrap();
        let reactions = &store.messages(CHAT).unwrap()[0].reactions;
        assert_eq!(*reactions, [("+".to_owned(), 1)]);
    }

    #[test]
    fn search_ignores_case_and_turkish_i() {
        let store = store();
        let mut found = message(CHAT, "a", false, 1);
        found.text = "İstanbul IŞIK".into();
        store.insert(&found).unwrap();
        for query in ["istanbul", "ışık", "  ISTANBUL "] {
            assert_eq!(store.search(query, 10).unwrap().len(), 1, "{query}");
        }
        assert!(store.search("ankara", 10).unwrap().is_empty());
        assert!(store.search("", 10).unwrap().is_empty());
    }

    #[test]
    fn pinned_chats_come_first_and_mutes_expire() {
        let store = store();
        store
            .insert(&message("1@s.whatsapp.net", "a", false, 1))
            .unwrap();
        store
            .insert(&message("2@s.whatsapp.net", "a", false, 2))
            .unwrap();
        store.set_pinned("1@s.whatsapp.net", true).unwrap();
        store
            .set_muted_until("1@s.whatsapp.net", MUTE_FOREVER)
            .unwrap();
        store.set_muted_until("2@s.whatsapp.net", 10).unwrap();
        let chats = store.chats().unwrap();
        assert_eq!(chats[0].id, "1@s.whatsapp.net");
        assert!(chats[0].muted && !chats[1].muted);
    }

    /// Checks the bytes on disk, including the write-ahead log.
    #[test]
    fn database_files_hold_no_readable_content() {
        let dir = std::env::temp_dir().join(format!("wa-store-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("m.db"), Cipher::new(&[9; 32])).unwrap();
        let mut secret = message(CHAT, "a", false, 1);
        secret.text = "PLAINTEXT-BODY".into();
        store.insert(&secret).unwrap();
        store
            .set_contact(CHAT, "PLAINTEXT-NAME", NameSource::Contact)
            .unwrap();
        store.set_subject(CHAT, "PLAINTEXT-SUBJECT").unwrap();
        store
            .set_reaction(CHAT, "a", ME, "PLAINTEXT-EMOJI")
            .unwrap();
        store.set_raw(CHAT, "a", b"PLAINTEXT-RAW").unwrap();
        for entry in std::fs::read_dir(&dir).unwrap() {
            let bytes = std::fs::read(entry.unwrap().path()).unwrap();
            assert!(!bytes.windows(9).any(|w| w == b"PLAINTEXT"));
        }
        drop(store);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn content_is_not_stored_in_clear_text() {
        let store = store();
        store.insert(&message(CHAT, "a", false, 1)).unwrap();
        let body: Vec<u8> = store
            .db
            .query_row("SELECT body FROM messages", [], |row| row.get(0))
            .unwrap();
        assert!(!body.windows(4).any(|w| w == b"text"));
    }
}
