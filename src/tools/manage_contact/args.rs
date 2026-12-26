//! Flat arguments and field exclusivity for `manage_contact`.

use rmcp::schemars::JsonSchema;
use serde::Deserialize;

use crate::tools::shared::{invalid_field, reject_unexpected, require_nonblank};

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "rmcp::schemars")]
pub struct ManageContactArgs {
    /// One contact or contact-segment action: sync, get_avatar, update, delete, import, create_group, update_group, delete_group, add_to_group, or remove_from_group.
    pub action: String,
    /// Single JID or phone number. Required for get_avatar and update.
    pub contact: Option<String>,
    /// New display name. Required for update.
    pub name: Option<String>,
    /// JIDs, contact IDs, or phone numbers. Required for delete, add_to_group, and remove_from_group; optional inline list for import.
    pub contacts: Option<Vec<String>>,
    /// Local .csv/.xlsx/.xls path for import. Do not combine with contacts.
    pub file_path: Option<String>,
    /// Optional spreadsheet phone column header (import only).
    pub phone_column: Option<String>,
    /// Optional spreadsheet name column header (import only).
    pub name_column: Option<String>,
    /// Optional default country code for local numbers (import only).
    pub default_country_code: Option<String>,
    /// Existing contact segment ID (optional for import; alternative to group_name for group actions).
    pub group_id: Option<String>,
    /// Contact segment name (required for create_group; optional for import; alternative to group_id for existing segments).
    pub group_name: Option<String>,
    /// New contact segment name (creates a segment for import; renames a segment for update_group).
    pub new_group_name: Option<String>,
    /// Segment description (create_group and update_group only).
    pub description: Option<String>,
    /// Optional hex badge color such as #53bdeb; pass empty string to reset (create_group and update_group only).
    pub color: Option<String>,
    /// Account ID from status (used for sync and optional import linking).
    pub account_id: Option<String>,
}

impl ManageContactArgs {
    /// Validates action-dependent field requirements and rejects misplaced fields.
    pub fn validate(&self) -> Result<&str, String> {
        let action = self.action.trim();
        let reject_import_fields = |act: &str| -> Result<(), String> {
            reject_unexpected("manage_contact", "action", act, "file_path", &self.file_path)?;
            reject_unexpected("manage_contact", "action", act, "phone_column", &self.phone_column)?;
            reject_unexpected("manage_contact", "action", act, "name_column", &self.name_column)?;
            reject_unexpected("manage_contact", "action", act, "default_country_code", &self.default_country_code)?;
            Ok(())
        };

        match action {
            "sync" => {
                reject_unexpected("manage_contact", "action", action, "contact", &self.contact)?;
                reject_unexpected("manage_contact", "action", action, "name", &self.name)?;
                reject_unexpected("manage_contact", "action", action, "contacts", &self.contacts)?;
                reject_unexpected("manage_contact", "action", action, "group_id", &self.group_id)?;
                reject_unexpected("manage_contact", "action", action, "group_name", &self.group_name)?;
                reject_unexpected("manage_contact", "action", action, "new_group_name", &self.new_group_name)?;
                reject_unexpected("manage_contact", "action", action, "description", &self.description)?;
                reject_unexpected("manage_contact", "action", action, "color", &self.color)?;
                reject_import_fields(action)?;
            }
            "get_avatar" => {
                require_nonblank(
                    "manage_contact",
                    "contact",
                    self.contact.as_deref(),
                    "Pass contact with a JID or phone number.",
                )?;
                reject_unexpected("manage_contact", "action", action, "name", &self.name)?;
                reject_unexpected("manage_contact", "action", action, "contacts", &self.contacts)?;
                reject_unexpected("manage_contact", "action", action, "group_id", &self.group_id)?;
                reject_unexpected("manage_contact", "action", action, "group_name", &self.group_name)?;
                reject_unexpected("manage_contact", "action", action, "new_group_name", &self.new_group_name)?;
                reject_unexpected("manage_contact", "action", action, "description", &self.description)?;
                reject_unexpected("manage_contact", "action", action, "color", &self.color)?;
                reject_import_fields(action)?;
            }
            "update" => {
                require_nonblank("manage_contact", "contact", self.contact.as_deref(), "Pass the contact JID or phone number.")?;
                require_nonblank("manage_contact", "name", self.name.as_deref(), "Pass name with the new display name.")?;
                reject_unexpected("manage_contact", "action", action, "contacts", &self.contacts)?;
                reject_unexpected("manage_contact", "action", action, "group_id", &self.group_id)?;
                reject_unexpected("manage_contact", "action", action, "group_name", &self.group_name)?;
                reject_unexpected("manage_contact", "action", action, "new_group_name", &self.new_group_name)?;
                reject_unexpected("manage_contact", "action", action, "description", &self.description)?;
                reject_unexpected("manage_contact", "action", action, "color", &self.color)?;
                reject_import_fields(action)?;
            }
            "delete" => {
                if self.contacts.as_ref().is_none_or(|c| c.iter().all(|s| s.trim().is_empty())) {
                    return Err(invalid_field(
                        "manage_contact",
                        "delete requires a non-empty contacts list.",
                        None,
                        Some("Pass contacts with one or more JIDs, contact IDs, or phone numbers."),
                    ));
                }
                reject_unexpected("manage_contact", "action", action, "contact", &self.contact)?;
                reject_unexpected("manage_contact", "action", action, "name", &self.name)?;
                reject_unexpected("manage_contact", "action", action, "group_id", &self.group_id)?;
                reject_unexpected("manage_contact", "action", action, "group_name", &self.group_name)?;
                reject_unexpected("manage_contact", "action", action, "new_group_name", &self.new_group_name)?;
                reject_unexpected("manage_contact", "action", action, "description", &self.description)?;
                reject_unexpected("manage_contact", "action", action, "color", &self.color)?;
                reject_import_fields(action)?;
            }
            "import" => {
                reject_unexpected("manage_contact", "action", action, "contact", &self.contact)?;
                reject_unexpected("manage_contact", "action", action, "name", &self.name)?;
                reject_unexpected("manage_contact", "action", action, "description", &self.description)?;
                reject_unexpected("manage_contact", "action", action, "color", &self.color)?;
                let has_file = self.file_path.as_deref().is_some_and(|s| !s.trim().is_empty());
                let has_list = self.contacts.as_ref().is_some_and(|v| !v.is_empty());
                if has_file == has_list {
                    return Err(invalid_field(
                        "manage_contact",
                        "import requires exactly one of file_path or contacts.",
                        None,
                        Some("Supply either file_path (.csv/.xlsx/.xls) or an inline contacts list."),
                    ));
                }
            }
            "create_group" => {
                require_nonblank(
                    "manage_contact",
                    "group_name",
                    self.group_name.as_deref(),
                    "Pass group_name with the new contact segment name.",
                )?;
                reject_unexpected("manage_contact", "action", action, "contact", &self.contact)?;
                reject_unexpected("manage_contact", "action", action, "name", &self.name)?;
                reject_unexpected("manage_contact", "action", action, "contacts", &self.contacts)?;
                reject_unexpected("manage_contact", "action", action, "group_id", &self.group_id)?;
                reject_unexpected("manage_contact", "action", action, "new_group_name", &self.new_group_name)?;
                reject_import_fields(action)?;
            }
            "update_group" => {
                if self.group_id.is_none() && self.group_name.is_none() {
                    return Err(invalid_field(
                        "manage_contact",
                        "update_group requires group_id or group_name.",
                        None,
                        Some("Identify the contact group with group_id or group_name."),
                    ));
                }
                if self.group_id.is_some() && self.group_name.is_some() {
                    return Err(invalid_field(
                        "manage_contact",
                        "Pass either group_id or group_name, not both.",
                        None,
                        None,
                    ));
                }
                reject_unexpected("manage_contact", "action", action, "contact", &self.contact)?;
                reject_unexpected("manage_contact", "action", action, "name", &self.name)?;
                reject_unexpected("manage_contact", "action", action, "contacts", &self.contacts)?;
                reject_import_fields(action)?;
            }
            "delete_group" => {
                if self.group_id.is_none() && self.group_name.is_none() {
                    return Err(invalid_field(
                        "manage_contact",
                        "delete_group requires group_id or group_name.",
                        None,
                        None,
                    ));
                }
                if self.group_id.is_some() && self.group_name.is_some() {
                    return Err(invalid_field(
                        "manage_contact",
                        "Pass either group_id or group_name, not both.",
                        None,
                        None,
                    ));
                }
                reject_unexpected("manage_contact", "action", action, "contact", &self.contact)?;
                reject_unexpected("manage_contact", "action", action, "name", &self.name)?;
                reject_unexpected("manage_contact", "action", action, "contacts", &self.contacts)?;
                reject_unexpected("manage_contact", "action", action, "new_group_name", &self.new_group_name)?;
                reject_unexpected("manage_contact", "action", action, "description", &self.description)?;
                reject_unexpected("manage_contact", "action", action, "color", &self.color)?;
                reject_import_fields(action)?;
            }
            "add_to_group" | "remove_from_group" => {
                if self.group_id.is_none() && self.group_name.is_none() {
                    return Err(invalid_field(
                        "manage_contact",
                        format!("{action} requires group_id or group_name."),
                        None,
                        None,
                    ));
                }
                if self.contacts.as_ref().is_none_or(|c| c.iter().all(|s| s.trim().is_empty())) {
                    return Err(invalid_field(
                        "manage_contact",
                        format!("{action} requires a non-empty contacts list."),
                        None,
                        None,
                    ));
                }
                reject_unexpected("manage_contact", "action", action, "contact", &self.contact)?;
                reject_unexpected("manage_contact", "action", action, "name", &self.name)?;
                reject_unexpected("manage_contact", "action", action, "new_group_name", &self.new_group_name)?;
                reject_unexpected("manage_contact", "action", action, "description", &self.description)?;
                reject_unexpected("manage_contact", "action", action, "color", &self.color)?;
                reject_import_fields(action)?;
            }
            other => {
                return Err(invalid_field(
                    "manage_contact",
                    format!("Unsupported action '{other}'."),
                    None,
                    Some("Use one of: sync, get_avatar, update, delete, import, create_group, update_group, delete_group, add_to_group, remove_from_group."),
                ));
            }
        }
        Ok(action)
    }
}
