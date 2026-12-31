//! Flat arguments for `search_message`.

use rmcp::schemars::JsonSchema;
use serde::Deserialize;

use crate::archive::{ChatKind, MessageSearchSort};
use crate::tools::shared::{invalid_field, require_nonblank, resolve_limit};

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "rmcp::schemars")]
pub struct SearchMessageArgs {
    /// Nonempty plain-text search query (words must be at least 2 characters).
    pub query: String,
    /// Optional exact chat JID or phone number to scope the search.
    pub chat_id: Option<String>,
    /// Optional chat type filter: direct or group.
    pub kind: Option<String>,
    /// Sort order: relevance (default) or recent.
    pub sort: Option<String>,
    /// Maximum hits to return (1-100). Defaults to 30.
    pub limit: Option<usize>,
    /// Number of hits to skip for paging. Defaults to 0.
    pub offset: Option<usize>,
    /// Account ID from status. Omit to search across all accounts.
    pub account_id: Option<String>,
}

impl SearchMessageArgs {
    #[allow(clippy::type_complexity)]
    pub fn validate(
        &self,
    ) -> Result<(
        &str,
        Option<&str>,
        Option<ChatKind>,
        MessageSearchSort,
        usize,
        usize,
        Option<&str>,
    ), String> {
        let query = require_nonblank(
            "search_message",
            "query",
            Some(&self.query),
            "Pass a nonempty plain-text search query.",
        )?;
        let kind = match self.kind.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            None => None,
            Some("direct") => Some(ChatKind::Personal),
            Some("group") => Some(ChatKind::Group),
            Some(other) => {
                return Err(invalid_field(
                    "search_message",
                    format!("Unsupported kind '{other}'."),
                    None,
                    Some("Use kind: \"direct\" or \"group\", or omit kind."),
                ));
            }
        };
        let sort = match self.sort.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            None | Some("relevance") => MessageSearchSort::Relevance,
            Some("recent") => MessageSearchSort::Recent,
            Some(other) => {
                return Err(invalid_field(
                    "search_message",
                    format!("Unsupported sort '{other}'."),
                    None,
                    Some("Use sort: \"relevance\" (default) or \"recent\"."),
                ));
            }
        };
        let limit = resolve_limit("search_message", self.limit, 30, Some(100))?;
        Ok((
            query,
            self.chat_id.as_deref().map(str::trim).filter(|s| !s.is_empty()),
            kind,
            sort,
            limit,
            self.offset.unwrap_or(0),
            self.account_id.as_deref().map(str::trim).filter(|s| !s.is_empty()),
        ))
    }
}
