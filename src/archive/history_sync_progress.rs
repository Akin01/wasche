//! Progress of the history a phone sends in parts: the backfill right after a number is linked,
//! and history a full history sync request brought. Every history-sync part other than a
//! per-chat answer adds to the account's current run; a part after a quiet spell starts a new one.

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use super::Archive;

/// A run with no new part for this long has stopped: the phone finished without saying so, or
/// went offline. The next part starts a new run.
pub const HISTORY_SYNC_QUIET_MS: i64 = 3 * 60 * 1000;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS wa_history_sync_runs (
    account_id    TEXT PRIMARY KEY,
    started_ms    INTEGER NOT NULL,
    last_ms       INTEGER NOT NULL,             -- when the latest part was stored
    parts         INTEGER NOT NULL,
    messages      INTEGER NOT NULL,             -- new messages stored
    progress      INTEGER                       -- percent the phone reported last; NULL: none yet
);";

pub(super) fn migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(SCHEMA)?;
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HistorySyncRunState {
    /// Parts are arriving.
    Receiving,
    /// The phone reported 100%.
    Done,
    /// No part for [`HISTORY_SYNC_QUIET_MS`] and no 100%: finished, or the phone is offline.
    Quiet,
}

/// The history a phone is sending, or sent last.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistorySyncRun {
    pub started_ms: i64,
    pub last_ms: i64,
    pub parts: i64,
    pub messages: i64,
    /// Percent of the history sent, as the phone reported it; phones do not always report it.
    pub progress: Option<u32>,
    pub state: HistorySyncRunState,
}

fn current(conn: &Connection, account_id: &str, now_ms: i64) -> Result<Option<HistorySyncRun>> {
    Ok(conn
        .query_row(
            "SELECT started_ms, last_ms, parts, messages, progress
             FROM wa_history_sync_runs WHERE account_id = ?1",
            params![account_id],
            |row| {
                let last_ms: i64 = row.get(1)?;
                let progress: Option<u32> = row.get(4)?;
                let state = if progress.is_some_and(|p| p >= 100) {
                    HistorySyncRunState::Done
                } else if now_ms - last_ms >= HISTORY_SYNC_QUIET_MS {
                    HistorySyncRunState::Quiet
                } else {
                    HistorySyncRunState::Receiving
                };
                Ok(HistorySyncRun {
                    started_ms: row.get(0)?,
                    last_ms,
                    parts: row.get(2)?,
                    messages: row.get(3)?,
                    progress,
                    state,
                })
            },
        )
        .optional()?)
}

impl Archive {
    /// Adds one history-sync part (`messages` new messages stored, the phone's
    /// `progress` percent if it sent one) to the account's run, starting a new run when the
    /// last part came [`HISTORY_SYNC_QUIET_MS`] ago or more.
    pub fn record_history_sync_part(
        &self,
        account_id: &str,
        progress: Option<u32>,
        messages: usize,
        now_ms: i64,
    ) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO wa_history_sync_runs
                 (account_id, started_ms, last_ms, parts, messages, progress)
             VALUES (?1, ?2, ?2, 1, ?3, ?4)
             ON CONFLICT (account_id) DO UPDATE SET
                 started_ms = CASE WHEN ?2 - last_ms >= ?5 THEN ?2 ELSE started_ms END,
                 parts = CASE WHEN ?2 - last_ms >= ?5 THEN 1 ELSE parts + 1 END,
                 messages = CASE WHEN ?2 - last_ms >= ?5 THEN ?3 ELSE messages + ?3 END,
                 progress = CASE WHEN ?2 - last_ms >= ?5 THEN ?4 ELSE COALESCE(?4, progress) END,
                 last_ms = ?2",
            params![
                account_id,
                now_ms,
                messages as i64,
                progress,
                HISTORY_SYNC_QUIET_MS
            ],
        )?;
        Ok(())
    }

    /// The history the account's phone is sending, or sent last.
    pub fn history_sync_run(
        &self,
        account_id: &str,
        now_ms: i64,
    ) -> Result<Option<HistorySyncRun>> {
        let conn = self.conn.lock().unwrap();
        current(&conn, account_id, now_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_add_up_until_a_quiet_spell_starts_a_new_run() {
        let archive = Archive::in_memory().unwrap();
        assert_eq!(archive.history_sync_run("sales", 0).unwrap(), None);

        let t = 1_000_000;
        archive
            .record_history_sync_part("sales", None, 900, t)
            .unwrap();
        archive
            .record_history_sync_part("sales", Some(35), 1_100, t + 20_000)
            .unwrap();
        // A part without a percent keeps the last one.
        archive
            .record_history_sync_part("sales", None, 0, t + 40_000)
            .unwrap();
        let run = archive
            .history_sync_run("sales", t + 41_000)
            .unwrap()
            .unwrap();
        assert_eq!(
            run,
            HistorySyncRun {
                started_ms: t,
                last_ms: t + 40_000,
                parts: 3,
                messages: 2_000,
                progress: Some(35),
                state: HistorySyncRunState::Receiving,
            }
        );
        // Other accounts have their own run.
        assert_eq!(archive.history_sync_run("support", t).unwrap(), None);

        // Nothing new for a while: quiet, without a percent of 100.
        let later = t + 40_000 + HISTORY_SYNC_QUIET_MS;
        assert_eq!(
            archive
                .history_sync_run("sales", later)
                .unwrap()
                .unwrap()
                .state,
            HistorySyncRunState::Quiet
        );
        // The next part starts over.
        archive
            .record_history_sync_part("sales", Some(10), 70, later)
            .unwrap();
        let run = archive.history_sync_run("sales", later).unwrap().unwrap();
        assert_eq!(
            (run.started_ms, run.parts, run.messages, run.progress),
            (later, 1, 70, Some(10))
        );

        // 100% is done, and stays done when it goes quiet.
        archive
            .record_history_sync_part("sales", Some(100), 30, later + 1_000)
            .unwrap();
        for now in [later + 2_000, later + 1_000 + HISTORY_SYNC_QUIET_MS] {
            assert_eq!(
                archive
                    .history_sync_run("sales", now)
                    .unwrap()
                    .unwrap()
                    .state,
                HistorySyncRunState::Done
            );
        }
    }
}
