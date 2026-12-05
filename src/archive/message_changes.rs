//! Messages changed after they were sent: deleted for everyone (WhatsApp's revoke, by their
//! sender or by a group admin), edited (a new text or caption), or deleted by this number for
//! itself, here or on another of its devices. A revoke or an edit can arrive before the message
//! it names (history pages list the newer message first, and the offline queue keeps no
//! order), so it waits in `chat_message_pending_changes` until that message is stored.

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use std::str::FromStr;
use tracing::{debug, info};
use whatsapp_rust::features::message_edit;
use whatsapp_rust::prelude::{Jid, MessageExt, wa};
use whatsapp_rust::waproto::codec;

use super::Archive;
use super::group_chats::{
    ChatKind, ChatMessage, ChatMessageRow, MESSAGE_OR_PARENT, chat_kind, chat_message_by_row,
    shown_content, shown_message,
};
use super::read_state::now_ms;

/// Who deleted a message for everyone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Deletion {
    /// The message's sender.
    Sender,
    /// An admin of the group chat.
    Admin,
}

impl Deletion {
    /// The stored `chat_messages.deleted` value.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sender => "sender",
            Self::Admin => "admin",
        }
    }

    pub(super) fn parse(raw: &str) -> Option<Self> {
        match raw {
            "sender" => Some(Self::Sender),
            "admin" => Some(Self::Admin),
            _ => None,
        }
    }
}

/// Who sent a revoke or an edit: this number (from any of its devices), or someone known by
/// `jids` (the JID stored for them and the JIDs the message came with), which are matched
/// against the stored sender of the message it names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeAuthor {
    pub from_me: bool,
    pub jids: Vec<String>,
}

/// What a change does to the message it names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    /// Deleted for everyone.
    Revoke,
    /// Edited. `message` is the encoded message carrying the edit: a `protocolMessage` of type
    /// MESSAGE_EDIT, or a MESSAGE_EDIT `secretEncryptedMessage`, decrypted with the secret of
    /// the stored message. `wire_jids` name the sender as the envelope did (its JID, then its
    /// other JID), which the decryption needs.
    Edit {
        message: Vec<u8>,
        wire_jids: Vec<String>,
    },
    /// Deleted by this number for itself, here or on another of its devices.
    Remove,
}

impl ChangeKind {
    fn as_str(&self) -> &'static str {
        match self {
            Self::Revoke => "revoke",
            Self::Edit { .. } => "edit",
            Self::Remove => "remove",
        }
    }
}

/// A change of a stored message, or of one still to come.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageChange {
    pub chat_jid: String,
    /// The WhatsApp id of the message it changes.
    pub target_id: String,
    pub author: ChangeAuthor,
    /// When it was sent (unix ms).
    pub at_ms: i64,
    pub kind: ChangeKind,
}

/// A stored message, as deleting or editing it needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageTarget {
    pub chat_jid: String,
    pub message_id: String,
    pub sender_jid: Option<String>,
    pub from_me: bool,
    pub timestamp_ms: i64,
    pub kind: String,
    pub deleted: Option<Deletion>,
    /// This number is an admin of the group chat, as last stored.
    pub admin: bool,
}

impl MessageTarget {
    /// A text message, or a photo, video or document with its caption: what WhatsApp lets the
    /// sender edit.
    pub fn editable_kind(&self) -> bool {
        EDITABLE_KINDS.contains(&self.kind.as_str())
    }
}

/// The kinds of message whose text or caption an edit replaces.
const EDITABLE_KINDS: [&str; 4] = ["text", "image", "video", "document"];

/// The tables of message changes, created by [`migrate`].
const SCHEMA: &str = "
-- Revokes, edits and deletions for this number that arrived before the message they name,
-- applied when it is stored. One of each kind per message: the newest.
CREATE TABLE IF NOT EXISTS chat_message_pending_changes (
    account_id  TEXT NOT NULL,
    chat_jid    TEXT NOT NULL,
    target_id   TEXT NOT NULL,    -- the WhatsApp id of the message it changes
    kind        TEXT NOT NULL CHECK (kind IN ('revoke', 'edit', 'remove')),
    from_me     INTEGER NOT NULL, -- sent by this number
    author_jids TEXT NOT NULL,    -- the JIDs its sender is known by, space-separated
    wire_jids   TEXT NOT NULL,    -- an edit's sender as its envelope named it, space-separated
    at_ms       INTEGER NOT NULL, -- when it was sent
    message     BLOB,             -- an edit's encoded message
    received_ms INTEGER NOT NULL,
    PRIMARY KEY (account_id, chat_jid, target_id, kind)
) WITHOUT ROWID;

-- Rows removed from a chat (deleted for this number), so `?changed_since` polls of a chat
-- already open drop them. Kept for a few days.
CREATE TABLE IF NOT EXISTS chat_message_removals (
    account_id TEXT NOT NULL,
    chat_jid   TEXT NOT NULL,
    row_id     INTEGER NOT NULL,
    removed_ms INTEGER NOT NULL,
    PRIMARY KEY (account_id, chat_jid, row_id)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS idx_chat_message_removals
    ON chat_message_removals (account_id, chat_jid, removed_ms);

-- Cached media files of erased or removed messages (and link previews of edited ones), deleted
-- by the account's engine, which owns the cache folder.
CREATE TABLE IF NOT EXISTS chat_media_purges (
    account_id TEXT NOT NULL,
    chat_jid   TEXT NOT NULL,
    message_id TEXT NOT NULL,
    PRIMARY KEY (account_id, chat_jid, message_id)
) WITHOUT ROWID;

-- One-time data migrations already run, by name.
CREATE TABLE IF NOT EXISTS archive_migrations (
    name       TEXT PRIMARY KEY,
    applied_ms INTEGER NOT NULL
);";

/// The [`convert_history_stubs`] migration.
const HISTORY_STUBS_MIGRATION: &str = "deleted_message_history_stubs";

/// How long tombstones of removed rows are kept for `?changed_since` polls.
const REMOVAL_KEEP_MS: i64 = 3 * 24 * 3600 * 1000;

/// Adds the deletion and edit columns to the message table of older archives and creates the
/// tables of changes, in one transaction. Runs before the other message migrations, which
/// read the new columns.
pub(super) fn migrate(conn: &Connection) -> Result<()> {
    let has_column = |name: &str| -> rusqlite::Result<bool> {
        conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM pragma_table_info('chat_messages') WHERE name = ?1)",
            [name],
            |r| r.get(0),
        )
    };
    let (has_deleted, has_edited) = (has_column("deleted")?, has_column("edited_ms")?);
    let tx = conn.unchecked_transaction()?;
    if !has_deleted {
        tx.execute_batch(
            "ALTER TABLE chat_messages
                ADD COLUMN deleted TEXT CHECK (deleted IN ('sender', 'admin'));",
        )?;
    }
    if !has_edited {
        tx.execute_batch("ALTER TABLE chat_messages ADD COLUMN edited_ms INTEGER;")?;
    }
    tx.execute_batch(SCHEMA)?;
    tx.commit()?;
    Ok(())
}

/// Once (recorded in `archive_migrations`), turns the history notices older versions stored
/// for messages deleted for everyone into those messages, see [`convert_history_stubs`], in
/// one transaction. Runs after the second-message migration, whose tables erasing touches.
pub(super) fn migrate_history_stubs(conn: &Connection) -> Result<()> {
    let done: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM archive_migrations WHERE name = ?1)",
        [HISTORY_STUBS_MIGRATION],
        |r| r.get(0),
    )?;
    if done {
        return Ok(());
    }
    let tx = conn.unchecked_transaction()?;
    let converted = convert_history_stubs(&tx)?;
    tx.execute(
        "INSERT INTO archive_migrations (name, applied_ms) VALUES (?1, ?2)",
        params![HISTORY_STUBS_MIGRATION, now_ms()],
    )?;
    tx.commit()?;
    if converted > 0 {
        info!("Archive: {converted} history notices of deleted messages are deleted messages now");
    }
    Ok(())
}

/// Turns the history-sync stubs of messages deleted for everyone, which older versions stored
/// as notices (`revoke: <id>`, `admin revoke: <id>, <admin>`), into the messages they stand
/// for. WhatsApp keys such a stub by the revoke's own id, with the deleted message's time and
/// its id as the first parameter: the placeholder takes that id, so replies still name it, and
/// a stored copy of the message is erased instead. Returns how many stubs were converted.
pub(super) fn convert_history_stubs(conn: &Connection) -> Result<usize> {
    let stubs: Vec<(i64, String, String, String, String)> = conn
        .prepare(
            "SELECT id, account_id, chat_jid, message_id, body FROM chat_messages
             WHERE kind = 'system' AND (body IN ('revoke', 'admin revoke')
                OR body LIKE 'revoke: %' OR body LIKE 'admin revoke: %')",
        )?
        .query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let now = now_ms();
    for (row, account_id, chat_jid, stub_id, body) in &stubs {
        let (deletion, parameters) = match body.strip_prefix("admin revoke") {
            Some(rest) => (Deletion::Admin, rest),
            None => (
                Deletion::Sender,
                body.strip_prefix("revoke").unwrap_or_default(),
            ),
        };
        let target = parameters
            .strip_prefix(": ")
            .and_then(|p| p.split(',').next())
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .unwrap_or(stub_id);
        if target != stub_id {
            if let Some(stored) = stored_message(conn, account_id, chat_jid, target)? {
                if stored.deleted.is_none() {
                    erase(conn, account_id, chat_jid, &stored, deletion, now)?;
                }
                conn.execute("DELETE FROM chat_messages WHERE id = ?1", [row])?;
                continue;
            }
            conn.execute(
                "UPDATE chat_messages SET message_id = ?2 WHERE id = ?1",
                params![row, target],
            )?;
            conn.execute(
                "UPDATE OR IGNORE chat_message_receipts SET message_id = ?4
                 WHERE account_id = ?1 AND chat_jid = ?2 AND message_id = ?3",
                params![account_id, chat_jid, stub_id, target],
            )?;
        }
        conn.execute(
            "UPDATE chat_messages SET kind = 'text', body = NULL, deleted = ?2 WHERE id = ?1",
            params![row, deletion.as_str()],
        )?;
    }
    Ok(stubs.len())
}

/// Drops tombstones of rows removed more than a few days ago (polls of an open chat have long
/// read them) and changes whose message did not arrive within 30 days, as second messages do.
pub(super) fn prune(conn: &Connection) -> Result<()> {
    let now = now_ms();
    conn.execute(
        "DELETE FROM chat_message_removals WHERE removed_ms < ?1",
        [now - REMOVAL_KEEP_MS],
    )?;
    conn.execute(
        "DELETE FROM chat_message_pending_changes WHERE received_ms < ?1",
        [now - 30 * 24 * 3600 * 1000],
    )?;
    Ok(())
}

/// A stored message a change applies to.
struct Stored {
    row: i64,
    message_id: String,
    sender_jid: Option<String>,
    from_me: bool,
    kind: String,
    deleted: Option<Deletion>,
    raw: Option<Vec<u8>>,
}

/// The stored message `message_id` of chat `chat_jid`, or the one it is the second message of.
fn stored_message(
    conn: &Connection,
    account_id: &str,
    chat_jid: &str,
    message_id: &str,
) -> Result<Option<Stored>> {
    conn.prepare_cached(&format!(
        "SELECT m.id, m.message_id, m.sender_jid, m.from_me, m.kind, m.deleted, r.raw
         FROM chat_messages m LEFT JOIN chat_message_raw r ON r.message_id = m.id
         WHERE {MESSAGE_OR_PARENT}
         LIMIT 1"
    ))?
    .query_row(params![account_id, chat_jid, message_id], |r| {
        Ok(Stored {
            row: r.get(0)?,
            message_id: r.get(1)?,
            sender_jid: r.get(2)?,
            from_me: r.get(3)?,
            kind: r.get(4)?,
            deleted: r
                .get::<_, Option<String>>(5)?
                .as_deref()
                .and_then(Deletion::parse),
            raw: r.get(6)?,
        })
    })
    .optional()
    .map_err(Into::into)
}

/// Whether `author` sent the stored message `target` of chat `chat_jid`. In a personal chat
/// every message that is not this number's is the other person's.
fn is_author(chat_jid: &str, target: &Stored, author: &ChangeAuthor) -> bool {
    if target.from_me || author.from_me {
        return target.from_me && author.from_me;
    }
    chat_kind(chat_jid) != Some(ChatKind::Group)
        || target
            .sender_jid
            .as_deref()
            .is_some_and(|sender| author.jids.iter().any(|j| j == sender))
}

/// Queues the cached media files of the stored message `target` and of its second messages
/// for deletion.
fn queue_media_purges(
    conn: &Connection,
    account_id: &str,
    chat_jid: &str,
    target: &Stored,
) -> Result<()> {
    conn.prepare_cached(
        "INSERT OR IGNORE INTO chat_media_purges (account_id, chat_jid, message_id)
         SELECT ?1, ?2, ?3
         UNION ALL SELECT ?1, ?2, child_id FROM chat_message_children WHERE message_id = ?4",
    )?
    .execute(params![account_id, chat_jid, target.message_id, target.row])?;
    Ok(())
}

/// Drops the second messages still waiting for the message `parent_id`: the message is gone or
/// deleted, so they would bring back its media.
pub(super) fn drop_pending_children(
    conn: &Connection,
    account_id: &str,
    chat_jid: &str,
    parent_id: &str,
) -> Result<()> {
    conn.prepare_cached(
        "DELETE FROM chat_message_pending_children
         WHERE account_id = ?1 AND chat_jid = ?2 AND parent_id = ?3",
    )?
    .execute(params![account_id, chat_jid, parent_id])?;
    Ok(())
}

/// Erases what the stored message `target` of chat `chat_jid` said, as WhatsApp does when it is
/// deleted for everyone (`deletion` tells by whom): its text or caption, file name, MIME type,
/// thumbnail, quote, edit time and protobuf (media keys, link preview), its second messages
/// (HD and motion files), the reactions to it, its search entry (the index triggers follow the
/// text) and, through the account's engine, its cached media files. Its time, sender, kind,
/// status and receipts stay. Marked changed for `?changed_since` polls. Replies keep the
/// snippet they quote, as on the phone.
fn erase(
    conn: &Connection,
    account_id: &str,
    chat_jid: &str,
    target: &Stored,
    deletion: Deletion,
    now: i64,
) -> Result<()> {
    queue_media_purges(conn, account_id, chat_jid, target)?;
    conn.prepare_cached(
        "UPDATE chat_messages SET deleted = ?2, body = NULL, file_name = NULL, mime_type = NULL,
            thumbnail = NULL, quoted_id = NULL, quoted_sender = NULL, quoted_body = NULL,
            edited_ms = NULL, status_ms = ?3
         WHERE id = ?1",
    )?
    .execute(params![target.row, deletion.as_str(), now])?;
    conn.prepare_cached("DELETE FROM chat_message_raw WHERE message_id = ?1")?
        .execute([target.row])?;
    conn.prepare_cached("DELETE FROM chat_message_children WHERE message_id = ?1")?
        .execute([target.row])?;
    drop_pending_children(conn, account_id, chat_jid, &target.message_id)?;
    conn.prepare_cached(
        "DELETE FROM chat_message_pending_changes
         WHERE account_id = ?1 AND chat_jid = ?2 AND target_id = ?3 AND kind <> 'remove'",
    )?
    .execute(params![account_id, chat_jid, target.message_id])?;
    remove_reactions(conn, account_id, chat_jid, &target.message_id, now)
}

/// Erases the stored message `message_id` (see [`erase`]) for a copy of it that was deleted for
/// everyone (`deletion`), unless it is erased already.
pub(super) fn erase_stored(
    conn: &Connection,
    account_id: &str,
    chat_jid: &str,
    message_id: &str,
    deletion: Deletion,
    now: i64,
) -> Result<()> {
    if let Some(target) = stored_message(conn, account_id, chat_jid, message_id)?
        && target.deleted.is_none()
    {
        erase(conn, account_id, chat_jid, &target, deletion, now)?;
    }
    Ok(())
}

/// Removes the stored reactions to the message `message_id`.
fn remove_reactions(
    conn: &Connection,
    account_id: &str,
    chat_jid: &str,
    message_id: &str,
    now: i64,
) -> Result<()> {
    let reactions: Vec<i64> = conn
        .prepare_cached(
            "SELECT id FROM chat_messages
             WHERE account_id = ?1 AND chat_jid = ?2 AND kind = 'reaction' AND quoted_id = ?3",
        )?
        .query_map(params![account_id, chat_jid, message_id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for row in reactions {
        conn.prepare_cached("DELETE FROM chat_messages WHERE id = ?1")?
            .execute([row])?;
        add_tombstone(conn, account_id, chat_jid, row, now)?;
    }
    Ok(())
}

fn add_tombstone(
    conn: &Connection,
    account_id: &str,
    chat_jid: &str,
    row: i64,
    now: i64,
) -> Result<()> {
    conn.prepare_cached(
        "INSERT OR REPLACE INTO chat_message_removals (account_id, chat_jid, row_id, removed_ms)
         VALUES (?1, ?2, ?3, ?4)",
    )?
    .execute(params![account_id, chat_jid, row, now])?;
    Ok(())
}

/// Removes the stored message `target` from chat `chat_jid`, deleted for this number: its
/// protobuf, second messages, receipts, reactions, search entry, waiting changes and, through
/// the account's engine, its cached media files go with it, and a tombstone tells
/// `?changed_since` polls. A personal chat's newest-message time follows.
fn remove(
    conn: &Connection,
    account_id: &str,
    chat_jid: &str,
    target: &Stored,
    now: i64,
) -> Result<()> {
    queue_media_purges(conn, account_id, chat_jid, target)?;
    remove_reactions(conn, account_id, chat_jid, &target.message_id, now)?;
    conn.prepare_cached(
        "DELETE FROM chat_message_receipts
         WHERE account_id = ?1 AND chat_jid = ?2 AND (message_id = ?3
            OR message_id IN (SELECT child_id FROM chat_message_children WHERE message_id = ?4))",
    )?
    .execute(params![account_id, chat_jid, target.message_id, target.row])?;
    // The protobuf and the second messages go with the row (ON DELETE CASCADE).
    conn.prepare_cached("DELETE FROM chat_messages WHERE id = ?1")?
        .execute([target.row])?;
    add_tombstone(conn, account_id, chat_jid, target.row, now)?;
    drop_pending_children(conn, account_id, chat_jid, &target.message_id)?;
    conn.prepare_cached(
        "DELETE FROM chat_message_pending_changes
         WHERE account_id = ?1 AND chat_jid = ?2 AND target_id = ?3",
    )?
    .execute(params![account_id, chat_jid, target.message_id])?;
    if chat_kind(chat_jid) == Some(ChatKind::Personal) {
        conn.prepare_cached(
            "UPDATE wa_personal_chats SET last_message_ms = coalesce(
                (SELECT MAX(m.timestamp_ms) FROM chat_messages m
                 WHERE m.account_id = ?1 AND m.chat_jid = ?2),
                last_message_ms)
             WHERE account_id = ?1 AND jid = ?2",
        )?
        .execute(params![account_id, chat_jid])?;
    }
    Ok(())
}

/// The secret a message was sent with, which encrypted edits of it are keyed by.
fn message_secret(message: &wa::Message) -> Option<&[u8]> {
    [message, message.get_base_message()]
        .into_iter()
        .find_map(|m| {
            m.message_context_info
                .as_option()?
                .message_secret
                .as_deref()
                .filter(|s| !s.is_empty())
        })
}

/// The new content of the edit `message` of message `target_id`, and when it was made when the
/// edit tells: its `protocolMessage`, or the one its `secretEncryptedMessage` carries,
/// decrypted with the secret of the edited message (`target_raw`). WhatsApp only lets a
/// message's sender edit it, so the sender (`wire_jids`: its JID, then its other JID) is both
/// the original author and the editor in the decryption context.
fn edit_content(
    message: &wa::Message,
    target_id: &str,
    target_raw: Option<&[u8]>,
    wire_jids: &[String],
) -> Option<(wa::Message, Option<i64>)> {
    let decrypted;
    let envelope = [message, message.get_base_message()]
        .into_iter()
        .find_map(message_edit::extract_envelope);
    let protocol = match envelope {
        Some(envelope) => {
            let stored = codec::message_decode(target_raw?).ok()?;
            let secret = message_secret(&stored)?;
            let jids: Vec<Jid> = wire_jids
                .iter()
                .filter_map(|j| Jid::from_str(j).ok())
                .collect();
            let author = jids.first()?;
            let other = jids.get(1);
            decrypted = message_edit::decrypt_with_fallback(
                envelope.enc_payload,
                envelope.enc_iv,
                secret,
                target_id,
                author,
                author,
                other,
                other,
            )
            .map_err(|e| debug!("The edit of {target_id} was not decrypted: {e}"))
            .ok()?;
            decrypted.protocol_message.as_option()?
        }
        None => shown_message(message).protocol_message.as_option()?,
    };
    let edited = protocol.edited_message.as_option()?.clone();
    Some((edited, protocol.timestamp_ms.filter(|t| *t > 0)))
}

/// Applies an edit made at `at_ms` (its new content `edited`) to the stored message `target`,
/// unless it is deleted, of a kind with no text to edit, or already shows a newer edit: its
/// text or caption (the search entry follows) and, for a text message, its protobuf, so its
/// link preview is the edit's (a cached preview picture is purged). `false` when nothing
/// changed.
fn apply_edit(
    conn: &Connection,
    account_id: &str,
    chat_jid: &str,
    target: &Stored,
    edited: &wa::Message,
    at_ms: i64,
    now: i64,
) -> Result<bool> {
    if !EDITABLE_KINDS.contains(&target.kind.as_str()) {
        return Ok(false);
    }
    let Some(text) = shown_content(shown_message(edited)).and_then(|c| c.body) else {
        return Ok(false);
    };
    let changed = conn
        .prepare_cached(
            "UPDATE chat_messages SET body = ?2, edited_ms = ?3, status_ms = ?4
             WHERE id = ?1 AND deleted IS NULL AND (edited_ms IS NULL OR edited_ms < ?3)",
        )?
        .execute(params![target.row, text, at_ms, now])?
        > 0;
    if changed && target.kind == "text" {
        conn.prepare_cached(
            "INSERT OR REPLACE INTO chat_message_raw (message_id, raw) VALUES (?1, ?2)",
        )?
        .execute(params![target.row, codec::message_to_vec(edited)])?;
        conn.prepare_cached(
            "INSERT OR IGNORE INTO chat_media_purges (account_id, chat_jid, message_id)
             VALUES (?1, ?2, ?3)",
        )?
        .execute(params![account_id, chat_jid, target.message_id])?;
    }
    Ok(changed)
}

/// Applies `change` to the stored message `target`.
fn apply_to(
    conn: &Connection,
    account_id: &str,
    change: &MessageChange,
    target: &Stored,
    now: i64,
) -> Result<()> {
    let chat_jid = change.chat_jid.as_str();
    match &change.kind {
        ChangeKind::Revoke => {
            if target.deleted.is_some() {
                return Ok(());
            }
            let deletion = if is_author(chat_jid, target, &change.author) {
                Deletion::Sender
            } else if chat_kind(chat_jid) == Some(ChatKind::Group) {
                // WhatsApp only relays a revoke of someone else's message from a group admin.
                Deletion::Admin
            } else {
                debug!(
                    "Ignored a revoke of {} in {chat_jid} by someone who did not send it",
                    target.message_id
                );
                return Ok(());
            };
            erase(conn, account_id, chat_jid, target, deletion, now)
        }
        ChangeKind::Edit { message, wire_jids } => {
            if target.deleted.is_some() || !is_author(chat_jid, target, &change.author) {
                return Ok(());
            }
            let Ok(message) = codec::message_decode(message) else {
                return Ok(());
            };
            let Some((edited, sent_ms)) = edit_content(
                &message,
                &change.target_id,
                target.raw.as_deref(),
                wire_jids,
            ) else {
                return Ok(());
            };
            let at_ms = sent_ms.unwrap_or(change.at_ms);
            apply_edit(conn, account_id, chat_jid, target, &edited, at_ms, now).map(|_| ())
        }
        ChangeKind::Remove => remove(conn, account_id, chat_jid, target, now),
    }
}

/// Applies `change` to the message it names, or keeps it until that message is stored.
fn apply(conn: &Connection, account_id: &str, change: &MessageChange, now: i64) -> Result<()> {
    match stored_message(conn, account_id, &change.chat_jid, &change.target_id)? {
        Some(target) => apply_to(conn, account_id, change, &target, now),
        None => store_pending(conn, account_id, change, now),
    }
}

/// Keeps `change` until its message is stored; of several of one kind, the newest.
fn store_pending(
    conn: &Connection,
    account_id: &str,
    change: &MessageChange,
    now: i64,
) -> Result<()> {
    let (message, wire_jids) = match &change.kind {
        ChangeKind::Edit { message, wire_jids } => (Some(message.as_slice()), wire_jids.join(" ")),
        ChangeKind::Revoke | ChangeKind::Remove => (None, String::new()),
    };
    conn.prepare_cached(
        "INSERT INTO chat_message_pending_changes
            (account_id, chat_jid, target_id, kind, from_me, author_jids, wire_jids, at_ms,
             message, received_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
         ON CONFLICT (account_id, chat_jid, target_id, kind) DO UPDATE SET
            from_me = excluded.from_me, author_jids = excluded.author_jids,
            wire_jids = excluded.wire_jids, at_ms = excluded.at_ms, message = excluded.message,
            received_ms = excluded.received_ms
         WHERE excluded.at_ms > chat_message_pending_changes.at_ms",
    )?
    .execute(params![
        account_id,
        change.chat_jid,
        change.target_id,
        change.kind.as_str(),
        change.author.from_me,
        change.author.jids.join(" "),
        wire_jids,
        change.at_ms,
        message,
        now
    ])?;
    Ok(())
}

/// Applies to the newly stored message `message_id` of chat `chat_jid` the changes that arrived
/// before it: edits first, then a revoke, then a deletion for this number.
pub(super) fn apply_pending(
    conn: &Connection,
    account_id: &str,
    chat_jid: &str,
    message_id: &str,
    now: i64,
) -> Result<()> {
    let pending: Vec<MessageChange> = conn
        .prepare_cached(
            "SELECT kind, from_me, author_jids, wire_jids, at_ms, message
             FROM chat_message_pending_changes
             WHERE account_id = ?1 AND chat_jid = ?2 AND target_id = ?3
             ORDER BY CASE kind WHEN 'edit' THEN 0 WHEN 'revoke' THEN 1 ELSE 2 END",
        )?
        .query_map(params![account_id, chat_jid, message_id], |r| {
            let split =
                |s: String| -> Vec<String> { s.split_whitespace().map(str::to_string).collect() };
            let kind: String = r.get(0)?;
            Ok(MessageChange {
                chat_jid: chat_jid.to_string(),
                target_id: message_id.to_string(),
                author: ChangeAuthor {
                    from_me: r.get(1)?,
                    jids: split(r.get(2)?),
                },
                at_ms: r.get(4)?,
                kind: match kind.as_str() {
                    "revoke" => ChangeKind::Revoke,
                    "edit" => ChangeKind::Edit {
                        message: r.get::<_, Option<Vec<u8>>>(5)?.unwrap_or_default(),
                        wire_jids: split(r.get(3)?),
                    },
                    _ => ChangeKind::Remove,
                },
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    if pending.is_empty() {
        return Ok(());
    }
    conn.prepare_cached(
        "DELETE FROM chat_message_pending_changes
         WHERE account_id = ?1 AND chat_jid = ?2 AND target_id = ?3",
    )?
    .execute(params![account_id, chat_jid, message_id])?;
    for change in &pending {
        let Some(target) = stored_message(conn, account_id, chat_jid, message_id)? else {
            break;
        };
        apply_to(conn, account_id, change, &target, now)?;
    }
    Ok(())
}

/// Applies the waiting changes of chat `chat_jid` whose message is stored now: after a LID
/// chat moved into the phone-number chat, a message may sit in one and its change wait in the
/// other.
pub(super) fn apply_stored_pending(
    conn: &Connection,
    account_id: &str,
    chat_jid: &str,
) -> Result<()> {
    let targets: Vec<String> = conn
        .prepare_cached(
            "SELECT DISTINCT p.target_id FROM chat_message_pending_changes p
             JOIN chat_messages m ON m.account_id = p.account_id AND m.chat_jid = p.chat_jid
                AND m.message_id = p.target_id
             WHERE p.account_id = ?1 AND p.chat_jid = ?2",
        )?
        .query_map(params![account_id, chat_jid], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let now = now_ms();
    for target in targets {
        apply_pending(conn, account_id, chat_jid, &target, now)?;
    }
    Ok(())
}

/// A copy of the stored message `row.message_id` that carries its edited content, made at
/// `edited_ms` (a history sync lists an edited message so): the stored message takes it when
/// the same sender sent both and it is newer than the edit the message shows.
pub(super) fn apply_stored_edit(
    conn: &Connection,
    account_id: &str,
    row: &ChatMessageRow,
    edited_ms: i64,
    now: i64,
) -> Result<()> {
    let Some(target) = stored_message(conn, account_id, &row.chat_jid, &row.message_id)? else {
        return Ok(());
    };
    let author = ChangeAuthor {
        from_me: row.from_me,
        jids: row.sender_jid.iter().cloned().collect(),
    };
    if target.deleted.is_some() || !is_author(&row.chat_jid, &target, &author) {
        return Ok(());
    }
    let Some(edited) = row
        .raw
        .as_deref()
        .and_then(|raw| codec::message_decode(raw).ok())
    else {
        return Ok(());
    };
    apply_edit(
        conn,
        account_id,
        &row.chat_jid,
        &target,
        &edited,
        edited_ms,
        now,
    )
    .map(|_| ())
}

/// Removes the stored message `message_id` of chat `chat_jid` (see [`remove`]): a send that
/// failed. `false` when it is not stored.
pub(super) fn remove_stored(
    conn: &Connection,
    account_id: &str,
    chat_jid: &str,
    message_id: &str,
) -> Result<bool> {
    let Some(target) = stored_message(conn, account_id, chat_jid, message_id)?
        .filter(|t| t.message_id == message_id)
    else {
        return Ok(false);
    };
    remove(conn, account_id, chat_jid, &target, now_ms())?;
    Ok(true)
}

/// Row ids of the messages of chat `chat_jid` removed at or after `since_ms`.
pub(super) fn removed_since(
    conn: &Connection,
    account_id: &str,
    chat_jid: &str,
    since_ms: i64,
) -> Result<Vec<i64>> {
    let rows = conn
        .prepare_cached(
            "SELECT row_id FROM chat_message_removals
             WHERE account_id = ?1 AND chat_jid = ?2 AND removed_ms >= ?3
             ORDER BY row_id",
        )?
        .query_map(params![account_id, chat_jid, since_ms], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

impl Archive {
    /// Applies revokes, edits and deletions for this number to the stored messages they name;
    /// one whose message is not stored yet waits for it. A revoke erases the message (see
    /// [`erase`]) when its sender sent it or, in a group chat, when someone else did: a group
    /// admin, whose rights WhatsApp checked before relaying it. An edit applies when the
    /// message's sender made it and it is newer than the edit the message shows.
    pub fn apply_message_changes(&self, account_id: &str, changes: &[MessageChange]) -> Result<()> {
        if changes.is_empty() {
            return Ok(());
        }
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let now = now_ms();
        for change in changes {
            apply(&tx, account_id, change, now)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The stored message `message_id` of a chat (or the one it is the second message of), as
    /// deleting or editing it needs it; `None` when it is not stored.
    pub fn message_target(
        &self,
        account_id: &str,
        chat_jid: &str,
        message_id: &str,
    ) -> Result<Option<MessageTarget>> {
        let conn = self.conn.lock().unwrap();
        conn.prepare_cached(&format!(
            "SELECT m.message_id, m.sender_jid, m.from_me, m.timestamp_ms, m.kind, m.deleted,
                coalesce((SELECT g.self_role IN ('admin', 'superadmin') FROM wa_group_chats g
                    WHERE g.account_id = m.account_id AND g.jid = m.chat_jid), 0)
             FROM chat_messages m
             WHERE {MESSAGE_OR_PARENT}
             LIMIT 1"
        ))?
        .query_row(params![account_id, chat_jid, message_id], |r| {
            Ok(MessageTarget {
                chat_jid: chat_jid.to_string(),
                message_id: r.get(0)?,
                sender_jid: r.get(1)?,
                from_me: r.get(2)?,
                timestamp_ms: r.get(3)?,
                kind: r.get(4)?,
                deleted: r
                    .get::<_, Option<String>>(5)?
                    .as_deref()
                    .and_then(Deletion::parse),
                admin: r.get(6)?,
            })
        })
        .optional()
        .map_err(Into::into)
    }

    /// Erases a message this number deleted for everyone (`deletion`: as its sender, or as a
    /// group admin), see [`erase`]. The message as it shows now; `None` when it is not stored.
    pub fn delete_chat_message_for_everyone(
        &self,
        account_id: &str,
        chat_jid: &str,
        message_id: &str,
        deletion: Deletion,
    ) -> Result<Option<ChatMessage>> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let Some(target) = stored_message(&tx, account_id, chat_jid, message_id)? else {
            return Ok(None);
        };
        if target.deleted.is_none() {
            erase(&tx, account_id, chat_jid, &target, deletion, now_ms())?;
        }
        let message = chat_message_by_row(&tx, account_id, chat_jid, target.row)?;
        tx.commit()?;
        Ok(message)
    }

    /// Removes a message this number deleted for itself, see [`remove`]. Its row id; `None` when
    /// it is not stored.
    pub fn delete_chat_message_for_me(
        &self,
        account_id: &str,
        chat_jid: &str,
        message_id: &str,
    ) -> Result<Option<i64>> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let Some(target) = stored_message(&tx, account_id, chat_jid, message_id)? else {
            return Ok(None);
        };
        remove(&tx, account_id, chat_jid, &target, now_ms())?;
        tx.commit()?;
        Ok(Some(target.row))
    }

    /// Applies an edit this number made at `at_ms`: `content` is the message's new text or
    /// caption, as sent. The message as it shows now; `None` when it is not stored.
    pub fn edit_own_chat_message(
        &self,
        account_id: &str,
        chat_jid: &str,
        message_id: &str,
        content: &wa::Message,
        at_ms: i64,
    ) -> Result<Option<ChatMessage>> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let Some(target) = stored_message(&tx, account_id, chat_jid, message_id)? else {
            return Ok(None);
        };
        apply_edit(&tx, account_id, chat_jid, &target, content, at_ms, now_ms())?;
        let message = chat_message_by_row(&tx, account_id, chat_jid, target.row)?;
        tx.commit()?;
        Ok(message)
    }

    /// Takes the queue of cached media files to delete for an account, as `(chat JID, message
    /// id)`: of messages deleted for everyone or for this number, and the link previews of
    /// edited text messages.
    pub fn take_media_purges(&self, account_id: &str) -> Result<Vec<(String, String)>> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let purges = tx
            .prepare_cached(
                "SELECT chat_jid, message_id FROM chat_media_purges WHERE account_id = ?1",
            )?
            .query_map([account_id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<Vec<(String, String)>>>()?;
        if !purges.is_empty() {
            tx.execute(
                "DELETE FROM chat_media_purges WHERE account_id = ?1",
                [account_id],
            )?;
        }
        tx.commit()?;
        Ok(purges)
    }
}
