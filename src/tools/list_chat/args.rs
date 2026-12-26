//! Flat arguments for `list_chat`.

use rmcp::schemars::JsonSchema;
use serde::Deserialize;

use crate::archive::ChatKind;
use crate::tools::shared::invalid_field;

/// Input schema for `list_chat`.
///
/// Wasche accepts `personal` internally while this redesigned tool exposes `direct` or `group`
/// (accepting `personal` too in validation isn't confusing, wait — we keep strict `direct`/`group`
/// and show a clear recovery hint if someone passes `personal`).
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "rmcp::schemars")]
pub struct ListChatArgs {
    /// Optional subject, name, phone number, or JID filter.
    pub query: Option<String>,
    /// Optional chat type filter: direct or group.
    pub kind: Option<String>,
    /// Fetch the latest group list from WhatsApp first (connected accounts only). Defaults to false.
    pub refresh: Option<bool>,
    /// Account ID from status. Omit to list chats across all accounts.
    pub account_id: Option<String>,
}

/// Validated arguments returned by [`ListChatArgs::validate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValidatedListChatArgs<'a> {
    pub kind: Option<ChatKind>,
    pub query: Option<&'a str>,
    pub refresh: bool,
    pub account_id: Option<&'a str>,
}

impl ListChatArgs {
    pub fn validate(&self) -> Result<ValidatedListChatArgs<'_>, String> {
        let kind = match self.kind.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            None => None,
            Some("direct") => Some(ChatKind::Personal),
            Some("group") => Some(ChatKind::Group),
            Some(other) => {
                return Err(invalid_field(
                    "list_chat",
                    format!("Unsupported kind '{other}'."),
                    None,
                    Some("Use kind: \"direct\" or \"group\", or omit kind to list both."),
                ));
            }
        };
        let query = self.query.as_deref().map(str::trim).filter(|s| !s.is_empty());
        let account_id = self
            .account_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        Ok(ValidatedListChatArgs {
            kind,
            query,
            refresh: self.refresh.unwrap_or(false),
            account_id,
        })
    }
}
