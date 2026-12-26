//! Flat arguments for `get_message`.

use rmcp::schemars::JsonSchema;
use serde::Deserialize;

use crate::tools::shared::{invalid_field, require_nonblank, resolve_limit};

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "rmcp::schemars")]
pub struct GetMessageArgs {
    /// Exact chat JID or phone number.
    pub chat_id: String,
    /// Page size (1-200). Defaults to 50.
    pub limit: Option<usize>,
    /// Optional Unix timestamp in milliseconds; returns messages older than it. Do not combine with around_message_id or around_ms.
    pub before_ms: Option<i64>,
    /// Optional anchor message ID (e.g., from search_message).
    pub around_message_id: Option<String>,
    /// Optional Unix timestamp in milliseconds to center context around.
    pub around_ms: Option<i64>,
    /// Account ID from status. Omit to use the active account (default "default").
    pub account_id: Option<String>,
}

/// Validated arguments returned by [`GetMessageArgs::validate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValidatedGetMessageArgs<'a> {
    pub chat_id: &'a str,
    pub limit: usize,
    pub before_ms: Option<i64>,
    pub around_id: Option<&'a str>,
    pub around_ms: Option<i64>,
}

impl GetMessageArgs {
    pub fn validate(&self) -> Result<ValidatedGetMessageArgs<'_>, String> {
        let chat_id = require_nonblank(
            "get_message",
            "chat_id",
            Some(&self.chat_id),
            "Pass an exact chat ID from list_chat or a phone number.",
        )?;
        let limit = resolve_limit("get_message", self.limit, 50, Some(200))?;
        let around_id = self
            .around_message_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if self.before_ms.is_some() && (around_id.is_some() || self.around_ms.is_some()) {
            return Err(invalid_field(
                "get_message",
                "Cannot combine before_ms with around_message_id or around_ms.",
                Some(&format!("Chat ID: {chat_id}.")),
                Some("Supply either before_ms or one of around_message_id/around_ms."),
            ));
        }
        if around_id.is_some() && self.around_ms.is_some() {
            return Err(invalid_field(
                "get_message",
                "Cannot combine around_message_id and around_ms.",
                Some(&format!("Chat ID: {chat_id}.")),
                Some("Pass only one anchor: around_message_id or around_ms."),
            ));
        }
        Ok(ValidatedGetMessageArgs {
            chat_id,
            limit,
            before_ms: self.before_ms,
            around_id,
            around_ms: self.around_ms,
        })
    }
}
