//! Full history sync requests: an account asks its primary phone for the history of every chat
//! (#15). The phone answers with a response code, then any history it shares arrives as ordinary
//! history-sync notifications, which add to the request's message count.

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use super::{Archive, ArchiveError};

/// How long a request waits for the phone's answer before it counts as unanswered. Phones have
/// answered within about a second; a pending request blocks another one until then.
pub const FULL_SYNC_ANSWER_TIMEOUT_MS: i64 = 2 * 60 * 1000;

/// History stored within this long after a request counts towards it.
const FULL_SYNC_COUNT_WINDOW_MS: i64 = 24 * 3600 * 1000;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS wa_full_history_syncs (
    account_id        TEXT NOT NULL,
    request_id        TEXT NOT NULL,
    requested_ms      INTEGER NOT NULL,
    from_ts           INTEGER,                  -- unix seconds of the period's first day; NULL: the phone's default
    days              INTEGER,                  -- length of the period from from_ts; NULL: the phone's default
    response          TEXT,                     -- FullSyncResponse::as_str; NULL: no answer yet
    answered_ms       INTEGER,
    messages_received INTEGER NOT NULL DEFAULT 0, -- new messages stored since the answer
    last_received_ms  INTEGER,
    PRIMARY KEY (account_id, request_id)
);
CREATE INDEX IF NOT EXISTS idx_full_history_syncs_recent
    ON wa_full_history_syncs (account_id, requested_ms DESC);";

pub(super) fn migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(SCHEMA)?;
    Ok(())
}

/// The phone's answer to a full history sync request
/// (`PeerDataOperationResult.FullHistorySyncOnDemandResponseCode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FullSyncResponse {
    /// The phone shares its history; it arrives as history syncs.
    Success,
    TimeExpired,
    /// Declined on the phone.
    Declined,
    GenericError,
    /// The phone runs regular WhatsApp, which only shares full history at linking.
    NotBusiness,
    HostedDeviceNotConnected,
    HostedDeviceLoginTimeNotSet,
    MultiProviderNotConfigured,
    /// No code, or one this version does not know.
    Unknown,
}

impl FullSyncResponse {
    pub const ALL: [Self; 9] = [
        Self::Success,
        Self::TimeExpired,
        Self::Declined,
        Self::GenericError,
        Self::NotBusiness,
        Self::HostedDeviceNotConnected,
        Self::HostedDeviceLoginTimeNotSet,
        Self::MultiProviderNotConfigured,
        Self::Unknown,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::TimeExpired => "time_expired",
            Self::Declined => "declined",
            Self::GenericError => "generic_error",
            Self::NotBusiness => "not_business",
            Self::HostedDeviceNotConnected => "hosted_device_not_connected",
            Self::HostedDeviceLoginTimeNotSet => "hosted_device_login_time_not_set",
            Self::MultiProviderNotConfigured => "multi_provider_not_configured",
            Self::Unknown => "unknown",
        }
    }

    fn parse(raw: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|r| r.as_str() == raw)
            .unwrap_or(Self::Unknown)
    }

    /// The answer in plain words, for the dashboard and MCP.
    pub fn message(self) -> &'static str {
        match self {
            Self::Success => {
                "The phone is sending its history. Messages are stored as they arrive."
            }
            Self::TimeExpired => "The request expired before the phone handled it. Try again.",
            Self::Declined => "The request was declined on the phone.",
            Self::GenericError => "The phone could not share its history. Try again later.",
            Self::NotBusiness => {
                "Only the WhatsApp Business app shares full history on request. Re-link this number to load its history: WhatsApp sends it right after linking."
            }
            Self::HostedDeviceNotConnected
            | Self::HostedDeviceLoginTimeNotSet
            | Self::MultiProviderNotConfigured => {
                "The phone's WhatsApp Business hosting is not set up to share history."
            }
            Self::Unknown => "The phone answered with a code this version of wasche does not know.",
        }
    }
}

/// Where a request is: waiting for the phone, answered, or unanswered after
/// [`FULL_SYNC_ANSWER_TIMEOUT_MS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FullSyncState {
    Pending,
    Answered,
    NoAnswer,
}

/// A full history sync request and what came of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FullHistorySync {
    pub account_id: String,
    pub request_id: String,
    pub requested_ms: i64,
    /// Unix seconds of the requested period's first day; `None`: the phone's default.
    pub from: Option<i64>,
    /// Length of the requested period in days; `None`: the phone's default.
    pub days: Option<i64>,
    pub state: FullSyncState,
    pub response: Option<FullSyncResponse>,
    pub answered_ms: Option<i64>,
    /// New messages stored from the history the phone shared since its answer.
    pub messages_received: i64,
    pub last_received_ms: Option<i64>,
    /// The state in plain words.
    pub message: String,
}

impl FullHistorySync {
    fn from_row(row: &rusqlite::Row, now_ms: i64) -> rusqlite::Result<Self> {
        let requested_ms: i64 = row.get(2)?;
        let response = row
            .get::<_, Option<String>>(5)?
            .map(|r| FullSyncResponse::parse(&r));
        let state = match response {
            Some(_) => FullSyncState::Answered,
            None if now_ms - requested_ms < FULL_SYNC_ANSWER_TIMEOUT_MS => FullSyncState::Pending,
            None => FullSyncState::NoAnswer,
        };
        let message = match (state, response) {
            (_, Some(response)) => response.message(),
            (FullSyncState::Pending, _) => "Waiting for the phone to answer.",
            _ => "The phone did not answer. Keep WhatsApp open on the phone and try again.",
        };
        Ok(Self {
            account_id: row.get(0)?,
            request_id: row.get(1)?,
            requested_ms,
            from: row.get(3)?,
            days: row.get(4)?,
            state,
            response,
            answered_ms: row.get(6)?,
            messages_received: row.get(7)?,
            last_received_ms: row.get(8)?,
            message: message.to_string(),
        })
    }
}

const COLUMNS: &str = "account_id, request_id, requested_ms, from_ts, days, response, answered_ms,
    messages_received, last_received_ms";

fn latest(conn: &Connection, account_id: &str, now_ms: i64) -> Result<Option<FullHistorySync>> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {COLUMNS} FROM wa_full_history_syncs WHERE account_id = ?1
                 ORDER BY requested_ms DESC, rowid DESC LIMIT 1"
            ),
            params![account_id],
            |row| FullHistorySync::from_row(row, now_ms),
        )
        .optional()?)
}

impl Archive {
    /// Records a full history sync request before it is sent (the answer can arrive before the
    /// send returns). Refused with [`ArchiveError::Conflict`] while another request of the
    /// account still waits for the phone's answer.
    pub fn begin_full_history_sync(
        &self,
        account_id: &str,
        request_id: &str,
        from: Option<i64>,
        days: Option<i64>,
        now_ms: i64,
    ) -> Result<FullHistorySync> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        if let Some(waiting) = latest(&tx, account_id, now_ms)?
            && waiting.state == FullSyncState::Pending
        {
            return Err(ArchiveError::Conflict(format!(
                "A full history sync request ({}) is still waiting for the phone's answer",
                waiting.request_id
            ))
            .into());
        }
        tx.execute(
            "INSERT INTO wa_full_history_syncs (account_id, request_id, requested_ms, from_ts, days)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![account_id, request_id, now_ms, from, days],
        )?;
        let request = latest(&tx, account_id, now_ms)?
            .ok_or_else(|| anyhow::anyhow!("full history sync request {request_id} not stored"))?;
        tx.commit()?;
        Ok(request)
    }

    /// Forgets a request whose send failed, so it does not block the next one.
    pub fn cancel_full_history_sync(&self, account_id: &str, request_id: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "DELETE FROM wa_full_history_syncs WHERE account_id = ?1 AND request_id = ?2",
            params![account_id, request_id],
        )?;
        Ok(())
    }

    /// Stores the phone's answer to the request `request_id`; `false` when no request of the
    /// account has that id.
    pub fn record_full_history_sync_answer(
        &self,
        account_id: &str,
        request_id: &str,
        response: FullSyncResponse,
        now_ms: i64,
    ) -> Result<bool> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "UPDATE wa_full_history_syncs SET response = ?3, answered_ms = ?4
             WHERE account_id = ?1 AND request_id = ?2",
            params![account_id, request_id, response.as_str(), now_ms],
        )?;
        Ok(changed > 0)
    }

    /// Adds `stored` new messages of a history sync (other than a per-chat answer) to the
    /// account's latest full history sync request, when it is waiting or was answered with
    /// success within the last day. A request the phone refused counts nothing.
    pub fn count_full_history_sync_messages(
        &self,
        account_id: &str,
        stored: usize,
        now_ms: i64,
    ) -> Result<()> {
        if stored == 0 {
            return Ok(());
        }
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE wa_full_history_syncs
             SET messages_received = messages_received + ?2, last_received_ms = ?3
             WHERE rowid = (
                 SELECT rowid FROM wa_full_history_syncs WHERE account_id = ?1
                 ORDER BY requested_ms DESC, rowid DESC LIMIT 1
             )
               AND (response IS NULL OR response = 'success')
               AND requested_ms >= ?3 - ?4",
            params![account_id, stored as i64, now_ms, FULL_SYNC_COUNT_WINDOW_MS],
        )?;
        Ok(())
    }

    /// The account's latest full history sync request, if any.
    pub fn latest_full_history_sync(
        &self,
        account_id: &str,
        now_ms: i64,
    ) -> Result<Option<FullHistorySync>> {
        let conn = self.conn.lock().unwrap();
        latest(&conn, account_id, now_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn archive_error(err: anyhow::Error) -> ArchiveError {
        err.downcast::<ArchiveError>()
            .expect("expected a typed ArchiveError")
    }

    #[test]
    fn one_request_waits_at_a_time_and_unanswered_ones_expire() {
        let archive = Archive::in_memory().unwrap();
        let first = archive
            .begin_full_history_sync("sales", "R1", None, Some(30), 1_000)
            .unwrap();
        assert_eq!(first.state, FullSyncState::Pending);
        assert_eq!((first.from, first.days), (None, Some(30)));

        // Another account is independent; the same one is refused while R1 waits.
        archive
            .begin_full_history_sync("support", "S1", None, None, 1_000)
            .unwrap();
        assert!(matches!(
            archive_error(
                archive
                    .begin_full_history_sync("sales", "R2", None, None, 2_000)
                    .unwrap_err()
            ),
            ArchiveError::Conflict(_)
        ));

        // Past the timeout R1 counts as unanswered and no longer blocks.
        let later = 1_000 + FULL_SYNC_ANSWER_TIMEOUT_MS;
        let expired = archive
            .latest_full_history_sync("sales", later)
            .unwrap()
            .unwrap();
        assert_eq!(expired.state, FullSyncState::NoAnswer);
        let second = archive
            .begin_full_history_sync("sales", "R2", Some(1_700_000_000), None, later)
            .unwrap();
        assert_eq!(
            (second.request_id.as_str(), second.from),
            ("R2", Some(1_700_000_000))
        );

        // A request whose send failed is forgotten and blocks nothing.
        archive.cancel_full_history_sync("sales", "R2").unwrap();
        assert_eq!(
            archive
                .latest_full_history_sync("sales", later)
                .unwrap()
                .unwrap()
                .request_id,
            "R1"
        );
        archive
            .begin_full_history_sync("sales", "R3", None, None, later)
            .unwrap();
    }

    #[test]
    fn answers_and_message_counts() {
        let archive = Archive::in_memory().unwrap();
        archive
            .begin_full_history_sync("sales", "R1", None, None, 1_000)
            .unwrap();
        assert!(
            !archive
                .record_full_history_sync_answer("sales", "other", FullSyncResponse::Success, 1_500)
                .unwrap()
        );
        assert!(
            archive
                .record_full_history_sync_answer("sales", "R1", FullSyncResponse::Success, 1_500)
                .unwrap()
        );
        archive
            .count_full_history_sync_messages("sales", 40, 2_000)
            .unwrap();
        archive
            .count_full_history_sync_messages("sales", 2, 3_000)
            .unwrap();
        let answered = archive
            .latest_full_history_sync("sales", 3_000)
            .unwrap()
            .unwrap();
        assert_eq!(answered.state, FullSyncState::Answered);
        assert_eq!(answered.response, Some(FullSyncResponse::Success));
        assert_eq!(
            (
                answered.answered_ms,
                answered.messages_received,
                answered.last_received_ms
            ),
            (Some(1_500), 42, Some(3_000))
        );
        // An answer ends the wait: a new request is allowed right away.
        archive
            .begin_full_history_sync("sales", "R2", None, None, 3_000)
            .unwrap();

        // A refusal counts nothing, and says why in plain words.
        archive
            .record_full_history_sync_answer("sales", "R2", FullSyncResponse::NotBusiness, 3_100)
            .unwrap();
        archive
            .count_full_history_sync_messages("sales", 9, 3_200)
            .unwrap();
        let refused = archive
            .latest_full_history_sync("sales", 3_200)
            .unwrap()
            .unwrap();
        assert_eq!(refused.messages_received, 0);
        assert!(
            refused.message.contains("WhatsApp Business"),
            "{}",
            refused.message
        );

        // History long after a request is not counted towards it.
        archive
            .begin_full_history_sync("support", "S1", None, None, 0)
            .unwrap();
        archive
            .count_full_history_sync_messages("support", 5, FULL_SYNC_COUNT_WINDOW_MS + 1)
            .unwrap();
        assert_eq!(
            archive
                .latest_full_history_sync("support", FULL_SYNC_COUNT_WINDOW_MS + 1)
                .unwrap()
                .unwrap()
                .messages_received,
            0
        );
    }

    #[test]
    fn stored_responses_round_trip() {
        for response in FullSyncResponse::ALL {
            assert_eq!(FullSyncResponse::parse(response.as_str()), response);
        }
        assert_eq!(
            FullSyncResponse::parse("later_code"),
            FullSyncResponse::Unknown
        );
    }
}
