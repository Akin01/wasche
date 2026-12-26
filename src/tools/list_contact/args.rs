//! Flat arguments for `list_contact` (handles both `contacts` and `groups` views).

use rmcp::schemars::JsonSchema;
use serde::Deserialize;

use crate::tools::shared::{invalid_field, reject_unexpected, resolve_limit};

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "rmcp::schemars")]
pub struct ListContactArgs {
    /// What to list: contacts (default) or custom contact groups/segments (not @g.us group chats).
    pub view: Option<String>,
    /// Optional name, phone number, or exact JID filter (contacts view only).
    pub query: Option<String>,
    /// Optional contact segment ID from list_contact with view: groups (contacts view only).
    pub group_id: Option<String>,
    /// Optional contact segment name from list_contact with view: groups (contacts view only).
    pub group_name: Option<String>,
    /// Maximum contacts to return. Defaults to 50 (contacts view only).
    pub limit: Option<usize>,
    /// Number of contacts to skip for paging. Defaults to 0 (contacts view only).
    pub offset: Option<usize>,
    /// Account ID from status. Omit to filter across all archived contacts (contacts view only).
    pub account_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValidatedListContact<'a> {
    Contacts {
        query: Option<&'a str>,
        group_id: Option<&'a str>,
        group_name: Option<&'a str>,
        limit: usize,
        offset: usize,
        account_id: Option<&'a str>,
    },
    Groups,
}

impl ListContactArgs {
    pub fn validate(&self) -> Result<ValidatedListContact<'_>, String> {
        let view = self
            .view
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("contacts");

        match view {
            "groups" => {
                reject_unexpected("list_contact", "view", "groups", "query", &self.query)?;
                reject_unexpected("list_contact", "view", "groups", "group_id", &self.group_id)?;
                reject_unexpected("list_contact", "view", "groups", "group_name", &self.group_name)?;
                reject_unexpected("list_contact", "view", "groups", "limit", &self.limit)?;
                reject_unexpected("list_contact", "view", "groups", "offset", &self.offset)?;
                reject_unexpected("list_contact", "view", "groups", "account_id", &self.account_id)?;
                Ok(ValidatedListContact::Groups)
            }
            "contacts" => {
                if self.group_id.is_some() && self.group_name.is_some() {
                    return Err(invalid_field(
                        "list_contact",
                        "Cannot combine group_id and group_name.",
                        None,
                        Some("Provide either group_id or group_name, not both."),
                    ));
                }
                let limit = resolve_limit("list_contact", self.limit, 50, None)?;
                Ok(ValidatedListContact::Contacts {
                    query: self.query.as_deref().map(str::trim).filter(|s| !s.is_empty()),
                    group_id: self.group_id.as_deref().map(str::trim).filter(|s| !s.is_empty()),
                    group_name: self.group_name.as_deref().map(str::trim).filter(|s| !s.is_empty()),
                    limit,
                    offset: self.offset.unwrap_or(0),
                    account_id: self.account_id.as_deref().map(str::trim).filter(|s| !s.is_empty()),
                })
            }
            other => Err(invalid_field(
                "list_contact",
                format!("Unsupported view '{other}'."),
                None,
                Some("Use view: \"contacts\" (default) or \"groups\"."),
            )),
        }
    }
}
