//! Read state of the stored chats: where this number's own messages got to (their status, and
//! who got, read and played them), and each chat's read point and "marked unread" flag, kept in
//! step with the phone. Incoming messages newer than a chat's read point are unread.

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use super::Archive;
use super::group_chats::{ChatKind, chat_kind, chat_table, contact_name, phone_from_jid};
use super::media_children::parent_message_id;

/// Where one of this number's own messages got to. A status only moves forward: `pending` <
/// `sent` < `delivered` < `read` < `played`. `error` ranks below them all: any later progress
/// replaces it, and it only replaces `pending` and `sent`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageStatus {
    Error,
    Pending,
    Sent,
    Delivered,
    Read,
    Played,
}

impl MessageStatus {
    /// The stored `chat_messages.status` value.
    pub(super) fn code(self) -> i64 {
        self as i64
    }

    pub(super) fn from_code(code: i64) -> Option<Self> {
        Some(match code {
            0 => Self::Error,
            1 => Self::Pending,
            2 => Self::Sent,
            3 => Self::Delivered,
            4 => Self::Read,
            5 => Self::Played,
            _ => return None,
        })
    }
}

/// A receipt a member sent for an own message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReceiptKind {
    Delivered,
    Read,
    Played,
}

/// What one member (the person of a personal chat, or a member of a group chat) acknowledged of
/// an own message, in unix milliseconds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberReceipt {
    pub member_jid: String,
    pub delivered_ms: Option<i64>,
    pub read_ms: Option<i64>,
    pub played_ms: Option<i64>,
}

impl MemberReceipt {
    pub fn new(member_jid: String, kind: ReceiptKind, at_ms: i64) -> Self {
        let at = |k: ReceiptKind| (k == kind).then_some(at_ms);
        Self {
            member_jid,
            delivered_ms: at(ReceiptKind::Delivered),
            read_ms: at(ReceiptKind::Read),
            played_ms: at(ReceiptKind::Played),
        }
    }
}

/// How many members got, read and played an own group message. Cumulative: `delivered` counts
/// every member with any receipt and `read` those who read or played it. `total` is the number
/// of members other than this number, when the group's size is known.
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub struct ReceiptCounts {
    pub delivered: i64,
    pub read: i64,
    pub played: i64,
    pub total: Option<i64>,
}

/// The members' receipts of one own message.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct MessageReceipts {
    pub message_id: String,
    /// Members other than this number (1 in a personal chat), when known.
    pub total: Option<i64>,
    /// Members with any receipt: who read or played it first, then who only got it.
    pub members: Vec<MessageReceiptMember>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct MessageReceiptMember {
    pub jid: String,
    /// `+<digits>` when known.
    pub phone: Option<String>,
    pub name: Option<String>,
    pub delivered_ms: Option<i64>,
    pub read_ms: Option<i64>,
    pub played_ms: Option<i64>,
}

/// A stored chat's read state.
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub struct ChatReadState {
    pub unread_count: i64,
    pub marked_unread: bool,
    pub read_upto_ms: Option<i64>,
}

/// An unread incoming message, the target of a read receipt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnreadMessage {
    pub message_id: String,
    pub sender_jid: Option<String>,
    pub timestamp_ms: i64,
}

/// The newest message of a chat, history notices aside: what a read or unread sync names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LatestMessage {
    pub message_id: String,
    pub from_me: bool,
    pub sender_jid: Option<String>,
    pub timestamp_ms: i64,
}

/// What a history-sync conversation tells about its chat's read state: how many of its newest
/// incoming messages are unread, whether it is marked unread, and the newest message time it
/// covers (unix ms). Unread counts follow [`unread_message_filter`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HistoryReadState {
    pub unread_count: u32,
    pub marked_unread: bool,
    pub newest_ms: i64,
}

pub(super) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

/// Adds the read-state columns to the chat tables of older archives, in one transaction. Chats
/// stored before read state was kept start read at the time of the migration; own messages
/// stored before keep an unknown status.
pub(super) fn migrate(conn: &Connection) -> Result<()> {
    let has_column = |table: &str, column: &str| -> rusqlite::Result<bool> {
        conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)",
            params![table, column],
            |r| r.get(0),
        )
    };
    let tx = conn.unchecked_transaction()?;
    let now = now_ms();
    for table in ["wa_group_chats", "wa_personal_chats"] {
        if !has_column(table, "read_upto_ms")? {
            tx.execute_batch(&format!(
                "ALTER TABLE {table} ADD COLUMN read_upto_ms INTEGER;
                 ALTER TABLE {table} ADD COLUMN marked_unread INTEGER NOT NULL DEFAULT 0;"
            ))?;
            tx.execute(&format!("UPDATE {table} SET read_upto_ms = ?1"), [now])?;
        }
    }
    if !has_column("chat_messages", "status")? {
        tx.execute_batch(
            "ALTER TABLE chat_messages ADD COLUMN status INTEGER;
             ALTER TABLE chat_messages ADD COLUMN status_ms INTEGER;",
        )?;
    }
    // `?changed_since` polls of a chat read only its recently changed messages.
    tx.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_chat_messages_changes
            ON chat_messages (account_id, chat_jid, status_ms) WHERE status_ms IS NOT NULL;",
    )?;
    tx.commit()?;
    Ok(())
}

/// Drops the receipts of messages still not stored a week after their last receipt: receipts
/// of messages a chat does not show (protocol messages, poll votes).
pub(super) fn prune_receipts(conn: &Connection) -> Result<()> {
    conn.execute(
        "DELETE FROM chat_message_receipts
         WHERE max(coalesce(delivered_ms, 0), coalesce(read_ms, 0), coalesce(played_ms, 0)) < ?1
           AND NOT EXISTS (SELECT 1 FROM chat_messages m
               WHERE m.account_id = chat_message_receipts.account_id
                 AND m.chat_jid = chat_message_receipts.chat_jid
                 AND m.message_id = chat_message_receipts.message_id)",
        [now_ms() - 7 * 24 * 3600 * 1000],
    )?;
    Ok(())
}

/// The receipt counts of the message `m` (members with any receipt, who read or played it, who
/// played it), NULL for incoming messages.
pub(super) const RECEIPT_COUNT_COLUMNS: &str = "
    CASE WHEN m.from_me THEN (SELECT COUNT(*) FROM chat_message_receipts rc
        WHERE rc.account_id = m.account_id AND rc.chat_jid = m.chat_jid
          AND rc.message_id = m.message_id) END,
    CASE WHEN m.from_me THEN (SELECT COUNT(*) FROM chat_message_receipts rc
        WHERE rc.account_id = m.account_id AND rc.chat_jid = m.chat_jid
          AND rc.message_id = m.message_id
          AND (rc.read_ms IS NOT NULL OR rc.played_ms IS NOT NULL)) END,
    CASE WHEN m.from_me THEN (SELECT COUNT(*) FROM chat_message_receipts rc
        WHERE rc.account_id = m.account_id AND rc.chat_jid = m.chat_jid
          AND rc.message_id = m.message_id AND rc.played_ms IS NOT NULL) END";

/// The status and receipt counts an own message shows: its stored status, raised by the
/// receipts once all `total` members (1 in a personal chat) got, read or played it. Group
/// messages also show their counts. `counts` are (delivered, read, played).
pub(super) fn own_message_state(
    group: bool,
    total: Option<i64>,
    stored: Option<MessageStatus>,
    (delivered, read, played): (i64, i64, i64),
) -> (Option<MessageStatus>, Option<ReceiptCounts>) {
    let all = if group { total } else { Some(1) }.filter(|t| *t > 0);
    let reached = all.and_then(|all| {
        if played >= all {
            Some(MessageStatus::Played)
        } else if read >= all {
            Some(MessageStatus::Read)
        } else if delivered >= all {
            Some(MessageStatus::Delivered)
        } else {
            None
        }
    });
    let counts = group.then_some(ReceiptCounts {
        delivered,
        read,
        played,
        total,
    });
    (stored.max(reached), counts)
}

/// The members of a group chat other than this number, when its size is known.
pub(super) fn group_member_total(
    conn: &Connection,
    account_id: &str,
    chat_jid: &str,
) -> Result<Option<i64>> {
    let count: Option<i64> = conn
        .prepare_cached(
            "SELECT participant_count FROM wa_group_chats WHERE account_id = ?1 AND jid = ?2",
        )?
        .query_row(params![account_id, chat_jid], |r| r.get(0))
        .optional()?
        .flatten();
    Ok(count.filter(|c| *c >= 1).map(|c| c - 1))
}

/// Raises the status of the own message `message_id` (see [`MessageStatus`]); `true` when it
/// changed.
pub(super) fn raise_status(
    conn: &Connection,
    account_id: &str,
    chat_jid: &str,
    message_id: &str,
    status: MessageStatus,
    now_ms: i64,
) -> Result<bool> {
    let changed = conn
        .prepare_cached(
            "UPDATE chat_messages SET status = ?4, status_ms = ?5
             WHERE account_id = ?1 AND chat_jid = ?2 AND message_id = ?3 AND from_me = 1
               AND (status IS NULL
                    OR CASE WHEN ?4 = 0 THEN status IN (1, 2) ELSE status < ?4 END)",
        )?
        .execute(params![
            account_id,
            chat_jid,
            message_id,
            status.code(),
            now_ms
        ])?;
    Ok(changed > 0)
}

/// Stores member receipts of an own message, keeping the first time of each kind; `true` when
/// any of them was new.
pub(super) fn upsert_receipts(
    conn: &Connection,
    account_id: &str,
    chat_jid: &str,
    message_id: &str,
    receipts: &[MemberReceipt],
) -> Result<bool> {
    let mut upsert = conn.prepare_cached(
        "INSERT INTO chat_message_receipts
            (account_id, chat_jid, message_id, member_jid, delivered_ms, read_ms, played_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(account_id, chat_jid, message_id, member_jid) DO UPDATE SET
            delivered_ms = coalesce(chat_message_receipts.delivered_ms, excluded.delivered_ms),
            read_ms = coalesce(chat_message_receipts.read_ms, excluded.read_ms),
            played_ms = coalesce(chat_message_receipts.played_ms, excluded.played_ms)
         WHERE (chat_message_receipts.delivered_ms IS NULL AND excluded.delivered_ms IS NOT NULL)
            OR (chat_message_receipts.read_ms IS NULL AND excluded.read_ms IS NOT NULL)
            OR (chat_message_receipts.played_ms IS NULL AND excluded.played_ms IS NOT NULL)",
    )?;
    let mut changed = false;
    for r in receipts
        .iter()
        .filter(|r| r.delivered_ms.is_some() || r.read_ms.is_some() || r.played_ms.is_some())
    {
        changed |= upsert.execute(params![
            account_id,
            chat_jid,
            message_id,
            r.member_jid,
            r.delivered_ms,
            r.read_ms,
            r.played_ms
        ])? > 0;
    }
    Ok(changed)
}

/// Marks a stored own message as changed at `now_ms`, for `?changed_since` polls.
pub(super) fn touch_message(
    conn: &Connection,
    account_id: &str,
    chat_jid: &str,
    message_id: &str,
    now_ms: i64,
) -> Result<()> {
    conn.prepare_cached(
        "UPDATE chat_messages SET status_ms = ?4
         WHERE account_id = ?1 AND chat_jid = ?2 AND message_id = ?3 AND from_me = 1",
    )?
    .execute(params![account_id, chat_jid, message_id, now_ms])?;
    Ok(())
}

/// Moves a chat's read point forward to `upto_ms` (when given) and clears its "marked unread"
/// flag; `false` when the chat is not stored.
pub(super) fn mark_read_upto(
    conn: &Connection,
    account_id: &str,
    chat_jid: &str,
    upto_ms: Option<i64>,
) -> Result<bool> {
    let changed = conn
        .prepare_cached(&format!(
            "UPDATE {} SET marked_unread = 0, read_upto_ms = CASE WHEN ?3 IS NULL
                THEN read_upto_ms ELSE max(coalesce(read_upto_ms, ?3), ?3) END
             WHERE account_id = ?1 AND jid = ?2",
            chat_table(chat_jid)
        ))?
        .execute(params![account_id, chat_jid, upto_ms])?;
    Ok(changed > 0)
}

/// Sets a chat's read point from a history-sync conversation: exactly `unread_count` of its
/// newest stored incoming messages up to `newest_ms` stay unread (all of them when fewer are
/// stored), and newer ones keep their state. Skipped when the chat's read point is already past
/// `newest_ms`: what moved it there (a read on the phone, a reply) is newer than the sync.
pub(super) fn apply_history_read_state(
    conn: &Connection,
    account_id: &str,
    chat_jid: &str,
    state: &HistoryReadState,
) -> Result<()> {
    let table = chat_table(chat_jid);
    let current: Option<Option<i64>> = conn
        .prepare_cached(&format!(
            "SELECT read_upto_ms FROM {table} WHERE account_id = ?1 AND jid = ?2"
        ))?
        .query_row(params![account_id, chat_jid], |r| r.get(0))
        .optional()?;
    let Some(current) = current else {
        return Ok(());
    };
    if current.is_some_and(|c| c > state.newest_ms) {
        return Ok(());
    }
    let upto = if state.unread_count == 0 {
        state.newest_ms
    } else {
        let read: Option<i64> = conn
            .prepare_cached(concat!(
                "SELECT m.timestamp_ms FROM chat_messages m
                 WHERE m.account_id = ?1 AND m.chat_jid = ?2 AND m.timestamp_ms <= ?3 AND ",
                unread_message_filter!(),
                " ORDER BY m.timestamp_ms DESC, m.id DESC LIMIT 1 OFFSET ?4"
            ))?
            .query_row(
                params![account_id, chat_jid, state.newest_ms, state.unread_count],
                |r| r.get(0),
            )
            .optional()?;
        match read {
            Some(ts) => ts,
            None => {
                let oldest: Option<i64> = conn
                    .prepare_cached(concat!(
                        "SELECT MIN(m.timestamp_ms) FROM chat_messages m
                         WHERE m.account_id = ?1 AND m.chat_jid = ?2 AND m.timestamp_ms <= ?3
                           AND ",
                        unread_message_filter!()
                    ))?
                    .query_row(params![account_id, chat_jid, state.newest_ms], |r| r.get(0))?;
                oldest.map_or(state.newest_ms, |ts| ts - 1)
            }
        }
    };
    conn.prepare_cached(&format!(
        "UPDATE {table} SET read_upto_ms = ?3, marked_unread = ?4
         WHERE account_id = ?1 AND jid = ?2"
    ))?
    .execute(params![account_id, chat_jid, upto, state.marked_unread])?;
    Ok(())
}

impl Archive {
    /// Records `kind` receipts of `member_jid` for own messages of a chat, stored or not yet (a
    /// receipt can arrive before its message). A receipt for the second message of an HD photo
    /// or video counts for the photo or video. Returns how many were new.
    pub fn apply_member_receipts(
        &self,
        account_id: &str,
        chat_jid: &str,
        member_jid: &str,
        message_ids: &[String],
        kind: ReceiptKind,
        at_ms: i64,
    ) -> Result<usize> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let now = now_ms();
        let receipt = [MemberReceipt::new(member_jid.to_string(), kind, at_ms)];
        let mut changed = 0;
        for id in message_ids {
            let parent = parent_message_id(&tx, account_id, chat_jid, id)?;
            let id = parent.as_deref().unwrap_or(id);
            if upsert_receipts(&tx, account_id, chat_jid, id, &receipt)? {
                touch_message(&tx, account_id, chat_jid, id, now)?;
                changed += 1;
            }
        }
        tx.commit()?;
        Ok(changed)
    }

    /// Raises the status of stored own messages (see [`MessageStatus`]). Returns how many
    /// changed.
    pub fn raise_message_status(
        &self,
        account_id: &str,
        chat_jid: &str,
        message_ids: &[String],
        status: MessageStatus,
    ) -> Result<usize> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let now = now_ms();
        let mut changed = 0;
        for id in message_ids {
            changed += usize::from(raise_status(&tx, account_id, chat_jid, id, status, now)?);
        }
        tx.commit()?;
        Ok(changed)
    }

    /// A read on another device of this number (a self receipt for `message_ids`, sent at
    /// `at_ms`): moves the chat's read point to the newest of those messages that is stored,
    /// else to `at_ms`, and clears "marked unread". `false` when the chat is not stored.
    pub fn apply_self_read(
        &self,
        account_id: &str,
        chat_jid: &str,
        message_ids: &[String],
        at_ms: i64,
    ) -> Result<bool> {
        let conn = self.conn.lock().unwrap();
        let mut timestamp = conn.prepare_cached(
            "SELECT timestamp_ms FROM chat_messages
             WHERE account_id = ?1 AND chat_jid = ?2 AND message_id = ?3",
        )?;
        let mut newest = None;
        for id in message_ids {
            let parent = parent_message_id(&conn, account_id, chat_jid, id)?;
            let ts: Option<i64> = timestamp
                .query_row(
                    params![account_id, chat_jid, parent.as_deref().unwrap_or(id)],
                    |r| r.get(0),
                )
                .optional()?;
            newest = newest.max(ts);
        }
        mark_read_upto(&conn, account_id, chat_jid, Some(newest.unwrap_or(at_ms)))
    }

    /// Moves a chat's read point forward to `upto_ms` (when given) and clears "marked unread":
    /// a read synced from the phone. `false` when the chat is not stored.
    pub fn mark_chat_read_upto(
        &self,
        account_id: &str,
        chat_jid: &str,
        upto_ms: Option<i64>,
    ) -> Result<bool> {
        let conn = self.conn.lock().unwrap();
        mark_read_upto(&conn, account_id, chat_jid, upto_ms)
    }

    /// Marks every stored message of a chat read (the read point moves to the newest one) and
    /// clears "marked unread". `false` when the chat is not stored.
    pub fn mark_chat_read(&self, account_id: &str, chat_jid: &str) -> Result<bool> {
        let conn = self.conn.lock().unwrap();
        let newest: Option<i64> = conn
            .prepare_cached(
                "SELECT MAX(timestamp_ms) FROM chat_messages WHERE account_id = ?1 AND chat_jid = ?2",
            )?
            .query_row(params![account_id, chat_jid], |r| r.get(0))?;
        mark_read_upto(&conn, account_id, chat_jid, newest)
    }

    /// Marks a chat unread. `false` when the chat is not stored.
    pub fn mark_chat_unread(&self, account_id: &str, chat_jid: &str) -> Result<bool> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            &format!(
                "UPDATE {} SET marked_unread = 1 WHERE account_id = ?1 AND jid = ?2",
                chat_table(chat_jid)
            ),
            params![account_id, chat_jid],
        )?;
        Ok(changed > 0)
    }

    /// A stored chat's read state; `None` when the chat is not stored.
    pub fn chat_read_state(
        &self,
        account_id: &str,
        chat_jid: &str,
    ) -> Result<Option<ChatReadState>> {
        let conn = self.conn.lock().unwrap();
        conn.prepare_cached(&format!(
            "SELECT k.read_upto_ms, k.marked_unread, (SELECT COUNT(*) FROM chat_messages m
                WHERE m.account_id = k.account_id AND m.chat_jid = k.jid
                  AND m.timestamp_ms > COALESCE(k.read_upto_ms, -1) AND {})
             FROM {} k WHERE k.account_id = ?1 AND k.jid = ?2",
            unread_message_filter!(),
            chat_table(chat_jid)
        ))?
        .query_row(params![account_id, chat_jid], |r| {
            Ok(ChatReadState {
                read_upto_ms: r.get(0)?,
                marked_unread: r.get(1)?,
                unread_count: r.get(2)?,
            })
        })
        .optional()
        .map_err(Into::into)
    }

    /// The unread incoming messages of a chat, oldest first. The second message of an HD photo
    /// or video (or a motion photo) follows the message it completes: it was delivered as a
    /// message of its own, so it is read with it.
    pub fn unread_messages(&self, account_id: &str, chat_jid: &str) -> Result<Vec<UnreadMessage>> {
        let conn = self.conn.lock().unwrap();
        let messages = conn
            .prepare_cached(&format!(
                "WITH unread AS (
                    SELECT m.id, m.message_id, m.sender_jid, m.timestamp_ms
                    FROM {} k JOIN chat_messages m
                       ON m.account_id = k.account_id AND m.chat_jid = k.jid
                    WHERE k.account_id = ?1 AND k.jid = ?2
                      AND m.timestamp_ms > COALESCE(k.read_upto_ms, -1) AND {})
                 SELECT message_id, sender_jid, timestamp_ms, id, 0 FROM unread
                 UNION ALL
                 SELECT ch.child_id, u.sender_jid, u.timestamp_ms, u.id, 1
                 FROM unread u JOIN chat_message_children ch ON ch.message_id = u.id
                 ORDER BY 3, 4, 5",
                chat_table(chat_jid),
                unread_message_filter!(),
            ))?
            .query_map(params![account_id, chat_jid], |r| {
                Ok(UnreadMessage {
                    message_id: r.get(0)?,
                    sender_jid: r.get(1)?,
                    timestamp_ms: r.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(messages)
    }

    /// The newest stored message of a chat, history notices aside.
    pub fn latest_chat_message(
        &self,
        account_id: &str,
        chat_jid: &str,
    ) -> Result<Option<LatestMessage>> {
        let conn = self.conn.lock().unwrap();
        conn.prepare_cached(
            "SELECT message_id, from_me, sender_jid, timestamp_ms FROM chat_messages
             WHERE account_id = ?1 AND chat_jid = ?2 AND kind <> 'system'
             ORDER BY timestamp_ms DESC, id DESC LIMIT 1",
        )?
        .query_row(params![account_id, chat_jid], |r| {
            Ok(LatestMessage {
                message_id: r.get(0)?,
                from_me: r.get(1)?,
                sender_jid: r.get(2)?,
                timestamp_ms: r.get(3)?,
            })
        })
        .optional()
        .map_err(Into::into)
    }

    /// The members' receipts of an own message; `None` when the message is not stored or is not
    /// this number's.
    pub fn message_receipts(
        &self,
        account_id: &str,
        chat_jid: &str,
        message_id: &str,
    ) -> Result<Option<MessageReceipts>> {
        let conn = self.conn.lock().unwrap();
        let own: Option<bool> = conn
            .prepare_cached(
                "SELECT from_me FROM chat_messages
                 WHERE account_id = ?1 AND chat_jid = ?2 AND message_id = ?3",
            )?
            .query_row(params![account_id, chat_jid, message_id], |r| r.get(0))
            .optional()?;
        if own != Some(true) {
            return Ok(None);
        }
        let total = match chat_kind(chat_jid) {
            Some(ChatKind::Group) => group_member_total(&conn, account_id, chat_jid)?,
            _ => Some(1),
        };
        let members = conn
            .prepare_cached(&format!(
                "SELECT r.member_jid, c.phone_number, {name}, r.delivered_ms, r.read_ms,
                    r.played_ms
                 FROM chat_message_receipts r
                 LEFT JOIN contacts c ON c.id = r.member_jid
                 WHERE r.account_id = ?1 AND r.chat_jid = ?2 AND r.message_id = ?3
                 ORDER BY coalesce(r.read_ms, r.played_ms) IS NULL,
                    coalesce(r.read_ms, r.played_ms, r.delivered_ms), r.member_jid",
                name = contact_name("c"),
            ))?
            .query_map(params![account_id, chat_jid, message_id], |r| {
                let jid: String = r.get(0)?;
                Ok(MessageReceiptMember {
                    phone: phone_from_jid(&jid).or(r.get(1)?),
                    jid,
                    name: r.get(2)?,
                    delivered_ms: r.get(3)?,
                    read_ms: r.get(4)?,
                    played_ms: r.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Some(MessageReceipts {
            message_id: message_id.to_string(),
            total,
            members,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::{
        ChatMessageRow, Contact, GroupChatHistoryInfo, GroupChatOverview, MessageOrigin,
    };

    const GROUP: &str = "120363000000000001@g.us";
    const BUDI: &str = "628111@s.whatsapp.net";
    const SITI: &str = "628222@s.whatsapp.net";
    const SELF_PN: &str = "628999@s.whatsapp.net";

    /// A message in `chat`; own messages are sent from this device, others arrive live.
    fn message(chat: &str, id: &str, ts: i64, from_me: bool) -> ChatMessageRow {
        ChatMessageRow {
            chat_jid: chat.to_string(),
            message_id: id.to_string(),
            sender_jid: Some(if from_me { SELF_PN } else { BUDI }.to_string()),
            push_name: None,
            from_me,
            timestamp_ms: ts,
            kind: "text",
            body: Some(format!("body {id}")),
            file_name: None,
            mime_type: None,
            thumbnail: None,
            quoted_id: None,
            quoted_sender: None,
            quoted_body: None,
            raw: None,
            origin: if from_me {
                MessageOrigin::Sent
            } else {
                MessageOrigin::Live
            },
            status: from_me.then_some(MessageStatus::Pending),
            receipts: Vec::new(),
            child_of: None,
            deleted: None,
            edited_ms: None,
        }
    }

    /// An archive where account `work` has a five-member group (this number included).
    fn archive_with_group() -> Archive {
        let archive = Archive::in_memory().unwrap();
        archive
            .sync_group_chat_overviews(
                "work",
                &[GroupChatOverview {
                    jid: GROUP.to_string(),
                    subject: Some("Family".to_string()),
                    participant_count: Some(5),
                    ..Default::default()
                }],
                1,
            )
            .unwrap();
        archive
    }

    fn unread(archive: &Archive, chat: &str) -> i64 {
        archive
            .chat_read_state("work", chat)
            .unwrap()
            .unwrap()
            .unread_count
    }

    fn shown(archive: &Archive, chat: &str, id: &str) -> crate::archive::ChatMessage {
        archive
            .list_chat_messages("work", chat, None, None, 200)
            .unwrap()
            .messages
            .into_iter()
            .find(|m| m.message_id == id)
            .unwrap()
    }

    fn ids(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|id| id.to_string()).collect()
    }

    #[test]
    fn test_own_message_status_only_moves_forward() {
        let archive = archive_with_group();
        archive
            .insert_chat_messages("work", &[message(BUDI, "m1", 1_000, true)])
            .unwrap();
        let raise = |status| {
            archive
                .raise_message_status("work", BUDI, &ids(&["m1"]), status)
                .unwrap()
        };
        assert_eq!(
            shown(&archive, BUDI, "m1").status,
            Some(MessageStatus::Pending)
        );
        assert_eq!(raise(MessageStatus::Sent), 1);
        assert_eq!(raise(MessageStatus::Pending), 0);
        assert_eq!(raise(MessageStatus::Read), 1);
        assert_eq!(raise(MessageStatus::Delivered), 0);
        assert_eq!(raise(MessageStatus::Error), 0);
        assert_eq!(
            shown(&archive, BUDI, "m1").status,
            Some(MessageStatus::Read)
        );

        // An error replaces pending and sent only, and later progress replaces it.
        archive
            .insert_chat_messages("work", &[message(BUDI, "m2", 2_000, true)])
            .unwrap();
        let raise2 = |status| {
            archive
                .raise_message_status("work", BUDI, &ids(&["m2"]), status)
                .unwrap()
        };
        assert_eq!(raise2(MessageStatus::Error), 1);
        assert_eq!(
            shown(&archive, BUDI, "m2").status,
            Some(MessageStatus::Error)
        );
        assert_eq!(raise2(MessageStatus::Delivered), 1);
        assert_eq!(
            shown(&archive, BUDI, "m2").status,
            Some(MessageStatus::Delivered)
        );

        // A history copy of a stored message raises its status but never lowers it.
        let mut history = message(BUDI, "m1", 1_000, true);
        history.origin = MessageOrigin::History;
        history.status = Some(MessageStatus::Played);
        archive.insert_chat_messages("work", &[history]).unwrap();
        assert_eq!(
            shown(&archive, BUDI, "m1").status,
            Some(MessageStatus::Played)
        );

        // Incoming messages have no status, and their ids take none.
        archive
            .insert_chat_messages("work", &[message(BUDI, "in", 3_000, false)])
            .unwrap();
        assert_eq!(raise(MessageStatus::Read), 0);
        assert_eq!(
            archive
                .raise_message_status("work", BUDI, &ids(&["in"]), MessageStatus::Read)
                .unwrap(),
            0
        );
        assert_eq!(shown(&archive, BUDI, "in").status, None);
        assert_eq!(shown(&archive, BUDI, "in").receipts, None);
    }

    #[test]
    fn test_group_receipts_count_members_and_raise_the_status() {
        let archive = archive_with_group();
        archive
            .upsert_contact(&Contact {
                id: SITI.to_string(),
                full_name: Some("Siti".to_string()),
                first_name: None,
                push_name: None,
                phone_number: Some("+628222".to_string()),
                avatar_url: None,
                updated_at: 1,
                groups: Vec::new(),
            })
            .unwrap();
        // A receipt can arrive before its message is stored.
        let members = [
            "628111@s.whatsapp.net",
            SITI,
            "55001@lid",
            "628444@s.whatsapp.net",
        ];
        archive
            .apply_member_receipts(
                "work",
                GROUP,
                members[0],
                &ids(&["g1"]),
                ReceiptKind::Delivered,
                5_000,
            )
            .unwrap();
        archive
            .insert_chat_messages("work", &[message(GROUP, "g1", 1_000, true)])
            .unwrap();
        archive
            .raise_message_status("work", GROUP, &ids(&["g1"]), MessageStatus::Sent)
            .unwrap();
        let counts = |archive: &Archive| {
            let m = shown(archive, GROUP, "g1");
            (m.status, m.receipts.unwrap())
        };
        let (status, receipts) = counts(&archive);
        assert_eq!(status, Some(MessageStatus::Sent));
        assert_eq!(
            receipts,
            ReceiptCounts {
                delivered: 1,
                read: 0,
                played: 0,
                total: Some(4),
            }
        );

        for member in &members[1..] {
            archive
                .apply_member_receipts(
                    "work",
                    GROUP,
                    member,
                    &ids(&["g1"]),
                    ReceiptKind::Delivered,
                    6_000,
                )
                .unwrap();
        }
        assert_eq!(counts(&archive).0, Some(MessageStatus::Delivered));
        // Reads count as delivered too; a repeated receipt changes nothing.
        let read = |member: &str, at| {
            archive
                .apply_member_receipts("work", GROUP, member, &ids(&["g1"]), ReceiptKind::Read, at)
                .unwrap()
        };
        assert_eq!(read(SITI, 7_000), 1);
        assert_eq!(read(SITI, 9_000), 0);
        let (status, receipts) = counts(&archive);
        assert_eq!(status, Some(MessageStatus::Delivered));
        assert_eq!((receipts.delivered, receipts.read), (4, 1));
        for member in [members[0], members[2], members[3]] {
            read(member, 8_000);
        }
        assert_eq!(counts(&archive).0, Some(MessageStatus::Read));

        let info = archive
            .message_receipts("work", GROUP, "g1")
            .unwrap()
            .unwrap();
        assert_eq!(info.total, Some(4));
        assert_eq!(info.members.len(), 4);
        // Who read first comes first; times are the first of each kind.
        let siti = &info.members[0];
        assert_eq!(siti.jid, SITI);
        assert_eq!(siti.name.as_deref(), Some("Siti"));
        assert_eq!(siti.phone.as_deref(), Some("+628222"));
        assert_eq!(
            (siti.delivered_ms, siti.read_ms, siti.played_ms),
            (Some(6_000), Some(7_000), None)
        );
        let lid = info.members.iter().find(|m| m.jid == "55001@lid").unwrap();
        assert_eq!((lid.phone.as_deref(), lid.name.as_deref()), (None, None));

        // Incoming and unknown messages have no receipts to show.
        archive
            .insert_chat_messages("work", &[message(GROUP, "in", 2_000, false)])
            .unwrap();
        assert_eq!(archive.message_receipts("work", GROUP, "in").unwrap(), None);
        assert_eq!(
            archive.message_receipts("work", GROUP, "nope").unwrap(),
            None
        );
    }

    #[test]
    fn test_personal_receipts_raise_the_status_without_counts() {
        let archive = archive_with_group();
        archive
            .insert_chat_messages("work", &[message(BUDI, "p1", 1_000, true)])
            .unwrap();
        archive
            .apply_member_receipts("work", BUDI, BUDI, &ids(&["p1"]), ReceiptKind::Read, 2_000)
            .unwrap();
        let m = shown(&archive, BUDI, "p1");
        assert_eq!(m.status, Some(MessageStatus::Read));
        assert_eq!(m.receipts, None);
        let info = archive
            .message_receipts("work", BUDI, "p1")
            .unwrap()
            .unwrap();
        assert_eq!(info.total, Some(1));
        assert_eq!(info.members[0].read_ms, Some(2_000));
    }

    #[test]
    fn test_reads_move_the_read_point_and_unread_count() {
        let archive = archive_with_group();
        archive
            .insert_chat_messages(
                "work",
                &[
                    message(GROUP, "a", 1_000, false),
                    message(GROUP, "b", 2_000, false),
                    message(GROUP, "c", 3_000, false),
                ],
            )
            .unwrap();
        let mut reaction = message(GROUP, "r", 3_500, false);
        reaction.kind = "reaction";
        archive.insert_chat_messages("work", &[reaction]).unwrap();
        // A new chat has no read point: every incoming message is unread, reactions aside.
        assert_eq!(
            archive.chat_read_state("work", GROUP).unwrap(),
            Some(ChatReadState {
                unread_count: 3,
                marked_unread: false,
                read_upto_ms: None,
            })
        );
        assert_eq!(
            archive
                .unread_messages("work", GROUP)
                .unwrap()
                .iter()
                .map(|m| m.message_id.as_str())
                .collect::<Vec<_>>(),
            ["a", "b", "c"]
        );

        // Read on the phone: the read point moves to the newest message the receipt names.
        assert!(
            archive
                .apply_self_read("work", GROUP, &ids(&["a", "b", "gone"]), 9_000)
                .unwrap()
        );
        assert_eq!(unread(&archive, GROUP), 1);
        // Naming no stored message, it moves to the receipt time; it never moves back.
        archive
            .apply_self_read("work", GROUP, &ids(&["gone"]), 2_500)
            .unwrap();
        assert_eq!(unread(&archive, GROUP), 1);
        archive
            .apply_self_read("work", GROUP, &ids(&["gone"]), 3_000)
            .unwrap();
        assert_eq!(unread(&archive, GROUP), 0);

        // Marked unread on the phone, then read there again.
        assert!(archive.mark_chat_unread("work", GROUP).unwrap());
        let state = archive.chat_read_state("work", GROUP).unwrap().unwrap();
        assert!(state.marked_unread);
        assert_eq!(state.unread_count, 0);
        archive
            .insert_chat_messages("work", &[message(GROUP, "d", 4_000, false)])
            .unwrap();
        assert!(
            archive
                .mark_chat_read_upto("work", GROUP, Some(3_000))
                .unwrap()
        );
        let state = archive.chat_read_state("work", GROUP).unwrap().unwrap();
        assert!(!state.marked_unread);
        assert_eq!(state.unread_count, 1);

        // A reply reads the chat up to it.
        archive
            .insert_chat_messages("work", &[message(GROUP, "e", 5_000, true)])
            .unwrap();
        assert_eq!(unread(&archive, GROUP), 0);
        // Marking read here reads every stored message.
        archive
            .insert_chat_messages("work", &[message(GROUP, "f", 6_000, false)])
            .unwrap();
        assert_eq!(unread(&archive, GROUP), 1);
        assert!(archive.mark_chat_read("work", GROUP).unwrap());
        assert_eq!(
            archive
                .chat_read_state("work", GROUP)
                .unwrap()
                .unwrap()
                .read_upto_ms,
            Some(6_000)
        );

        for unknown in ["120363000000000009@g.us", SITI] {
            assert!(!archive.mark_chat_read("work", unknown).unwrap());
            assert!(!archive.mark_chat_unread("work", unknown).unwrap());
            assert!(!archive.apply_self_read("work", unknown, &[], 1).unwrap());
            assert_eq!(archive.chat_read_state("work", unknown).unwrap(), None);
        }
    }

    #[test]
    fn test_history_unread_count_marks_the_newest_incoming_messages_unread() {
        let archive = archive_with_group();
        let info = GroupChatHistoryInfo {
            jid: GROUP.to_string(),
            ..Default::default()
        };
        let mut rows: Vec<ChatMessageRow> = (1..=5)
            .map(|i| {
                let mut row = message(GROUP, &format!("h{i}"), i * 1_000, i == 4);
                row.origin = MessageOrigin::History;
                row
            })
            .collect();
        // A live message newer than the conversation keeps its own state.
        rows.push(message(GROUP, "live", 9_000, false));
        let ingest = |unread_count, marked_unread, newest_ms| {
            archive
                .ingest_group_chat_history(
                    "work",
                    &info,
                    &rows,
                    Some(&HistoryReadState {
                        unread_count,
                        marked_unread,
                        newest_ms,
                    }),
                    1,
                )
                .unwrap();
            archive.chat_read_state("work", GROUP).unwrap().unwrap()
        };
        // h3 and h5 are the two newest incoming messages up to 5 s (h4 is own).
        let state = ingest(2, false, 5_000);
        assert_eq!(state.read_upto_ms, Some(2_000));
        assert_eq!(state.unread_count, 3);
        // More unread than stored: every stored incoming message is unread.
        assert_eq!(ingest(10, false, 5_000).unread_count, 5);
        let state = ingest(0, true, 5_000);
        assert_eq!(state.read_upto_ms, Some(5_000));
        assert_eq!(state.unread_count, 1);
        assert!(state.marked_unread);
        // A read point past the conversation is newer than the sync and stays.
        archive.mark_chat_read("work", GROUP).unwrap();
        let state = ingest(3, false, 5_000);
        assert_eq!(state.read_upto_ms, Some(9_000));
        assert_eq!(state.unread_count, 0);
    }

    #[test]
    fn test_migration_starts_existing_chats_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("archive.db");
        {
            let archive = Archive::open(&path).unwrap();
            archive
                .sync_group_chat_overviews(
                    "work",
                    &[GroupChatOverview {
                        jid: GROUP.to_string(),
                        ..Default::default()
                    }],
                    1,
                )
                .unwrap();
            archive
                .insert_chat_messages(
                    "work",
                    &[
                        message(GROUP, "g1", 1_000, false),
                        message(BUDI, "p1", 1_000, false),
                    ],
                )
                .unwrap();
            assert_eq!(unread(&archive, GROUP), 1);
            // Back to the layout of an archive from before read state was kept.
            archive
                .conn
                .lock()
                .unwrap()
                .execute_batch(
                    "DROP INDEX idx_chat_messages_changes;
                     ALTER TABLE chat_messages DROP COLUMN status;
                     ALTER TABLE chat_messages DROP COLUMN status_ms;
                     ALTER TABLE wa_group_chats DROP COLUMN read_upto_ms;
                     ALTER TABLE wa_group_chats DROP COLUMN marked_unread;
                     ALTER TABLE wa_personal_chats DROP COLUMN read_upto_ms;
                     ALTER TABLE wa_personal_chats DROP COLUMN marked_unread;",
                )
                .unwrap();
        }
        let before = now_ms();
        let archive = Archive::open(&path).unwrap();
        for chat in [GROUP, BUDI] {
            let state = archive.chat_read_state("work", chat).unwrap().unwrap();
            assert_eq!(state.unread_count, 0, "{chat}");
            assert!(state.read_upto_ms.unwrap() >= before, "{chat}");
        }
        assert_eq!(shown(&archive, GROUP, "g1").status, None);
        // A message arriving after the migration is unread; opening again changes nothing.
        let later = now_ms() + 60_000;
        archive
            .insert_chat_messages("work", &[message(BUDI, "p2", later, false)])
            .unwrap();
        drop(archive);
        let archive = Archive::open(&path).unwrap();
        assert_eq!(unread(&archive, BUDI), 1);
        assert_eq!(unread(&archive, GROUP), 0);
    }

    #[test]
    fn test_changed_since_lists_messages_whose_ticks_changed() {
        let archive = archive_with_group();
        archive
            .insert_chat_messages(
                "work",
                &[
                    message(GROUP, "g1", 1_000, true),
                    message(GROUP, "g2", 2_000, true),
                    message(GROUP, "in", 3_000, false),
                ],
            )
            .unwrap();
        let first = archive.list_chat_message_changes("work", GROUP, 0).unwrap();
        assert!(first.messages.is_empty());
        std::thread::sleep(std::time::Duration::from_millis(2));
        archive
            .raise_message_status("work", GROUP, &ids(&["g2"]), MessageStatus::Sent)
            .unwrap();
        archive
            .apply_member_receipts("work", GROUP, BUDI, &ids(&["g1"]), ReceiptKind::Read, 5)
            .unwrap();
        let changes = archive
            .list_chat_message_changes("work", GROUP, first.now_ms)
            .unwrap();
        let changed: Vec<_> = changes
            .messages
            .iter()
            .map(|m| (m.message_id.as_str(), m.status))
            .collect();
        // Row order; g1 shows its receipt count, still short of every member.
        assert_eq!(
            changed,
            [
                ("g1", Some(MessageStatus::Pending)),
                ("g2", Some(MessageStatus::Sent))
            ]
        );
        assert_eq!(changes.messages[0].receipts.unwrap().read, 1);
        std::thread::sleep(std::time::Duration::from_millis(2));
        let none = archive
            .list_chat_message_changes("work", GROUP, changes.now_ms + 1)
            .unwrap();
        assert!(none.messages.is_empty());
        assert!(none.now_ms > changes.now_ms);
    }
}
