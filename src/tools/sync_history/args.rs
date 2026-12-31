//! Flat arguments for `sync_history`.

use rmcp::schemars::JsonSchema;
use serde::Deserialize;

use crate::tools::shared::{invalid_field, reject_unexpected, require_nonblank, resolve_limit};
use crate::whatsapp::MAX_FULL_SYNC_DAYS;

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "rmcp::schemars")]
pub struct SyncHistoryArgs {
    /// Sync scope: chat (one chat's older messages) or full (whole account, WhatsApp Business only).
    pub scope: String,
    /// Exact chat JID or phone number. Required when scope is chat.
    pub chat_id: Option<String>,
    /// Older messages to request for scope chat (1-200). Defaults to 50.
    pub count: Option<usize>,
    /// Days of history to request for scope full (1-3650).
    pub days: Option<u32>,
    /// Optional start Unix timestamp in seconds for scope full.
    pub from_timestamp: Option<u64>,
    /// Account ID from status. Omit to use the active account (default "default").
    pub account_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValidatedSyncHistory<'a> {
    Chat { chat_id: &'a str, count: usize },
    Full { days: Option<u32>, from_timestamp: Option<u64> },
}

impl SyncHistoryArgs {
    pub fn validate(&self) -> Result<ValidatedSyncHistory<'_>, String> {
        let scope = self.scope.trim();
        match scope {
            "chat" => {
                reject_unexpected("sync_history", "scope", "chat", "days", &self.days)?;
                reject_unexpected("sync_history", "scope", "chat", "from_timestamp", &self.from_timestamp)?;
                let chat_id = require_nonblank(
                    "sync_history",
                    "chat_id",
                    self.chat_id.as_deref(),
                    "Call sync_history with {\"scope\":\"chat\",\"chat_id\":\"6281@s.whatsapp.net\"}.",
                )?;
                let count = resolve_limit("sync_history", self.count, 50, Some(200))?;
                Ok(ValidatedSyncHistory::Chat { chat_id, count })
            }
            "full" => {
                reject_unexpected("sync_history", "scope", "full", "chat_id", &self.chat_id)?;
                reject_unexpected("sync_history", "scope", "full", "count", &self.count)?;
                if let Some(d) = self.days
                    && !(1..=MAX_FULL_SYNC_DAYS).contains(&d)
                {
                    return Err(invalid_field(
                        "sync_history",
                        format!("days ({d}) must be between 1 and {MAX_FULL_SYNC_DAYS}."),
                        None,
                        None,
                    ));
                }
                Ok(ValidatedSyncHistory::Full {
                    days: self.days,
                    from_timestamp: self.from_timestamp,
                })
            }
            other => Err(invalid_field(
                "sync_history",
                format!("Unsupported scope '{other}'."),
                None,
                Some("Use scope: \"chat\" or \"full\"."),
            )),
        }
    }
}
