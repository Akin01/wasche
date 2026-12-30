//! What a campaign recipient already received of a message sent in several parts (one per
//! attachment), so the next attempt continues instead of starting over.
//!
//! Parts belong to a delivery, named by the recipient's `outbound_stanza_id`. Clearing that ID
//! starts the message over: the next claim creates a new one, and older parts no longer count.

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};

use super::{Archive, BroadcastRecipient, RECIPIENT_COLUMNS, new_message_id};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS broadcast_message_parts (
    recipient_id INTEGER NOT NULL REFERENCES broadcast_recipients(id) ON DELETE CASCADE,
    delivery_id  TEXT NOT NULL,     -- the recipient's outbound_stanza_id
    part_key     TEXT NOT NULL,     -- the file's content, or the text on its own
    account_id   TEXT NOT NULL,     -- the sender; WhatsApp only knows message_id from it
    message_id   TEXT NOT NULL,     -- stored before the send, reused by every later attempt
    with_text    INTEGER NOT NULL,  -- carries the message text
    sent_at      INTEGER,           -- NULL: unknown whether it went out
    PRIMARY KEY (recipient_id, delivery_id, part_key)
);";

pub(super) fn migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(SCHEMA)?;
    Ok(())
}

/// A worker's hold on the recipient it is sending to.
#[derive(Clone, Copy, Debug)]
pub struct DeliveryLease<'a> {
    pub recipient_id: i64,
    /// The recipient's `outbound_stanza_id`.
    pub delivery_id: &'a str,
    pub account_id: &'a str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessagePart {
    pub key: String,
    pub message_id: String,
    pub with_text: bool,
    pub sent: bool,
}

fn renew(conn: &Connection, lease: &DeliveryLease, now: i64) -> Result<bool> {
    let renewed = conn.execute(
        "UPDATE broadcast_recipients SET claimed_at = ?1
         WHERE id = ?2 AND status = 'typing' AND claimed_by = ?3 AND outbound_stanza_id = ?4",
        params![now, lease.recipient_id, lease.account_id, lease.delivery_id],
    )?;
    Ok(renewed > 0)
}

impl Archive {
    /// The delivery's parts, in the order they were first sent.
    pub fn message_parts(&self, lease: &DeliveryLease) -> Result<Vec<MessagePart>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare_cached(
            "SELECT part_key, message_id, with_text, sent_at IS NOT NULL
             FROM broadcast_message_parts WHERE recipient_id = ?1 AND delivery_id = ?2
             ORDER BY rowid",
        )?;
        let parts = stmt.query_map(params![lease.recipient_id, lease.delivery_id], |row| {
            Ok(MessagePart {
                key: row.get(0)?,
                message_id: row.get(1)?,
                with_text: row.get(2)?,
                sent: row.get(3)?,
            })
        })?;
        Ok(parts.collect::<rusqlite::Result<_>>()?)
    }

    /// Stores a part and its message ID (`message_id`, or a new one) just before it is sent,
    /// and renews the lease. A part an earlier attempt stored keeps its ID. `None` when the
    /// lease is lost: the part must not be sent.
    pub fn begin_message_part(
        &self,
        lease: &DeliveryLease,
        key: &str,
        with_text: bool,
        message_id: Option<&str>,
        now: i64,
    ) -> Result<Option<String>> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        if !renew(&tx, lease, now)? {
            return Ok(None);
        }
        let message_id = message_id.map_or_else(new_message_id, ToString::to_string);
        let message_id: String = tx.query_row(
            "INSERT INTO broadcast_message_parts
                (recipient_id, delivery_id, part_key, account_id, message_id, with_text)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT DO UPDATE SET with_text = excluded.with_text
             RETURNING message_id",
            params![
                lease.recipient_id,
                lease.delivery_id,
                key,
                lease.account_id,
                message_id,
                with_text
            ],
            |row| row.get(0),
        )?;
        tx.commit()?;
        Ok(Some(message_id))
    }

    pub fn mark_message_part_sent(&self, lease: &DeliveryLease, key: &str, now: i64) -> Result<()> {
        self.conn.lock().unwrap().execute(
            "UPDATE broadcast_message_parts SET sent_at = ?1
             WHERE recipient_id = ?2 AND delivery_id = ?3 AND part_key = ?4",
            params![now, lease.recipient_id, lease.delivery_id, key],
        )?;
        Ok(())
    }

    /// Drops a part that certainly never went out, so any sender can start the message.
    pub fn forget_message_part(&self, lease: &DeliveryLease, key: &str) -> Result<()> {
        self.conn.lock().unwrap().execute(
            "DELETE FROM broadcast_message_parts
             WHERE recipient_id = ?1 AND delivery_id = ?2 AND part_key = ?3 AND sent_at IS NULL",
            params![lease.recipient_id, lease.delivery_id, key],
        )?;
        Ok(())
    }

    /// Restarts the lease's timeout. `false` when the worker no longer holds the recipient:
    /// the campaign was aborted or re-run, or the lease expired.
    pub fn renew_delivery_lease(&self, lease: &DeliveryLease, now: i64) -> Result<bool> {
        renew(&self.conn.lock().unwrap(), lease, now)
    }

    /// Whether the recipient still waits for this delivery, and not for a newer one or none.
    pub fn is_current_delivery(&self, lease: &DeliveryLease) -> Result<bool> {
        Ok(self.conn.lock().unwrap().query_row(
            "SELECT EXISTS (SELECT 1 FROM broadcast_recipients
                            WHERE id = ?1 AND outbound_stanza_id = ?2)",
            params![lease.recipient_id, lease.delivery_id],
            |row| row.get(0),
        )?)
    }

    /// Queued recipients whose message a sender already started, with that sender.
    pub fn started_recipients(
        &self,
        campaign_id: i64,
    ) -> Result<Vec<(BroadcastRecipient, String)>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT {RECIPIENT_COLUMNS},
                    (SELECT p.account_id FROM broadcast_message_parts p
                     WHERE p.recipient_id = broadcast_recipients.id
                       AND p.delivery_id = broadcast_recipients.outbound_stanza_id
                     LIMIT 1) AS started_by
             FROM broadcast_recipients
             WHERE campaign_id = ?1 AND status = 'queued' AND started_by IS NOT NULL
             ORDER BY id"
        ))?;
        let rows = stmt.query_map(params![campaign_id], |row| {
            Ok((Self::map_recipient_row(row)?, row.get("started_by")?))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Fails a recipient unless a worker claimed it in the meantime.
    pub fn fail_queued_recipient(&self, recipient_id: i64, reason: &str, now: i64) -> Result<bool> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let campaign_id: Option<i64> = tx
            .query_row(
                "UPDATE broadcast_recipients
                 SET status = 'failed', error_reason = ?1, sent_at = ?2, is_new = 0
                 WHERE id = ?3 AND status = 'queued'
                 RETURNING campaign_id",
                params![reason, now, recipient_id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(campaign_id) = campaign_id else {
            return Ok(false);
        };
        tx.execute(
            "UPDATE broadcast_campaigns SET updated_at = ?1, failed_count =
                (SELECT COUNT(*) FROM broadcast_recipients
                 WHERE campaign_id = ?2 AND status = 'failed')
             WHERE id = ?2",
            params![now, campaign_id],
        )?;
        tx.commit()?;
        Ok(true)
    }
}
