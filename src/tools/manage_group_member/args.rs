//! Flat arguments for `manage_group_member`.

use rmcp::schemars::JsonSchema;
use serde::Deserialize;

use crate::tools::shared::{invalid_field, reject_unexpected, require_nonblank};
use crate::whatsapp::GroupMemberAction;

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "rmcp::schemars")]
pub struct ManageGroupMemberArgs {
    /// Exact WhatsApp group chat JID (... @g.us).
    pub chat_id: String,
    /// One group membership operation: add, remove, promote, demote, or leave.
    pub action: String,
    /// Exact member JIDs or phone numbers. Required for add, remove, promote, and demote. Omit for leave.
    pub member_ids: Option<Vec<String>>,
    /// Account ID from status. Omit to use the active account (default "default").
    pub account_id: Option<String>,
}

impl ManageGroupMemberArgs {
    pub fn validate(&self) -> Result<(&str, GroupMemberAction, Vec<&str>), String> {
        let chat_id = require_nonblank(
            "manage_group_member",
            "chat_id",
            Some(&self.chat_id),
            "Pass a WhatsApp group chat JID ending in @g.us.",
        )?;
        if !chat_id.ends_with("@g.us") {
            return Err(invalid_field(
                "manage_group_member",
                "chat_id must be a WhatsApp group chat ending in @g.us.",
                Some(&format!("Received: {chat_id}.")),
                Some("Use list_chat with kind: \"group\" to find exact group JIDs."),
            ));
        }
        let action = GroupMemberAction::parse(&self.action).ok_or_else(|| {
            invalid_field(
                "manage_group_member",
                format!("Unsupported action '{}'.", self.action.trim()),
                None,
                Some("Use one of: add, remove, promote, demote, leave."),
            )
        })?;
        if action == GroupMemberAction::Leave {
            reject_unexpected("manage_group_member", "action", "leave", "member_ids", &self.member_ids)?;
            return Ok((chat_id, action, Vec::new()));
        }
        let members: Vec<&str> = self
            .member_ids
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect();
        if members.is_empty() {
            return Err(invalid_field(
                "manage_group_member",
                format!("Action '{}' requires a non-empty member_ids list.", action.as_str()),
                Some(&format!("Chat ID: {chat_id}.")),
                Some("Pass member_ids from get_chat (include_members: true) or list_contact."),
            ));
        }
        Ok((chat_id, action, members))
    }
}
