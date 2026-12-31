//! Flat arguments for `manage_campaign_audience`.

use rmcp::schemars::JsonSchema;
use serde::Deserialize;

use crate::tools::list_campaign::args::parse_id;
use crate::tools::shared::{invalid_field, require_nonblank};

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "rmcp::schemars")]
pub struct ManageCampaignAudienceArgs {
    /// Action: add_recipients, import_recipients, remove_recipients, resend_recipient, attach_media, remove_attachment, set_attachment_mode, add_sender, or remove_sender.
    pub action: String,
    /// Target campaign ID (numeric string).
    pub campaign_id: String,
    /// Recipients to add: objects ({phone_number/jid, name, custom_fields}) or plain phone/JID strings (add_recipients only).
    pub recipients: Option<Vec<serde_json::Value>>,
    /// Recipient IDs (numeric strings) to delete (remove_recipients only).
    pub recipient_ids: Option<Vec<String>>,
    /// Single recipient ID (numeric string) to requeue (resend_recipient only).
    pub recipient_id: Option<String>,
    /// Contact segment ID whose members to add (add_recipients only).
    pub group_id: Option<String>,
    /// Contact segment name whose members to add (add_recipients only).
    pub group_name: Option<String>,
    /// Local file path (import_recipients or attach_media).
    pub file_path: Option<String>,
    /// Attachment file name (optional for remove_attachment; required for set_attachment_mode).
    pub file_name: Option<String>,
    /// Attachment delivery mode: media or document (attach_media and set_attachment_mode).
    pub send_as: Option<String>,
    /// Optional spreadsheet phone column header (import_recipients only).
    pub phone_column: Option<String>,
    /// Optional spreadsheet name column header (import_recipients only).
    pub name_column: Option<String>,
    /// Optional default country code (add_recipients and import_recipients).
    pub default_country_code: Option<String>,
    /// Sender account ID (required for add_sender and remove_sender).
    pub account_id: Option<String>,
}

impl ManageCampaignAudienceArgs {
    pub fn validate(&self) -> Result<(&str, i64), String> {
        let campaign_id = parse_id("manage_campaign_audience", "campaign_id", Some(&self.campaign_id))?;
        let action = self.action.trim();
        match action {
            "add_recipients" => {
                let has_recs = self.recipients.as_ref().is_some_and(|v| !v.is_empty());
                let has_group = self.group_id.is_some() || self.group_name.is_some();
                if !has_recs && !has_group {
                    return Err(invalid_field(
                        "manage_campaign_audience",
                        "add_recipients requires recipients, group_id, or group_name.",
                        Some(&format!("Campaign ID: {campaign_id}.")),
                        None,
                    ));
                }
            }
            "import_recipients" => {
                require_nonblank(
                    "manage_campaign_audience",
                    "file_path",
                    self.file_path.as_deref(),
                    "Pass file_path to a .csv, .xlsx, or .xls spreadsheet.",
                )?;
            }
            "remove_recipients" => {
                if self.recipient_ids.as_ref().is_none_or(|v| v.is_empty()) {
                    return Err(invalid_field(
                        "manage_campaign_audience",
                        "remove_recipients requires a non-empty recipient_ids list.",
                        None,
                        None,
                    ));
                }
            }
            "resend_recipient" => {
                parse_id("manage_campaign_audience", "recipient_id", self.recipient_id.as_deref())?;
            }
            "attach_media" => {
                require_nonblank(
                    "manage_campaign_audience",
                    "file_path",
                    self.file_path.as_deref(),
                    "Pass file_path to a local media or document file.",
                )?;
            }
            "remove_attachment" => {}
            "set_attachment_mode" => {
                require_nonblank(
                    "manage_campaign_audience",
                    "file_name",
                    self.file_name.as_deref(),
                    "Pass file_name of the attachment to update.",
                )?;
                let mode = self.send_as.as_deref().map(str::trim).unwrap_or("");
                if !matches!(mode, "media" | "document") {
                    return Err(invalid_field(
                        "manage_campaign_audience",
                        "set_attachment_mode requires send_as to be 'media' or 'document'.",
                        None,
                        None,
                    ));
                }
            }
            "add_sender" | "remove_sender" => {
                require_nonblank(
                    "manage_campaign_audience",
                    "account_id",
                    self.account_id.as_deref(),
                    "Pass account_id from status.",
                )?;
            }
            other => {
                return Err(invalid_field(
                    "manage_campaign_audience",
                    format!("Unsupported action '{other}'."),
                    None,
                    Some("Use one of: add_recipients, import_recipients, remove_recipients, resend_recipient, attach_media, remove_attachment, set_attachment_mode, add_sender, remove_sender."),
                ));
            }
        }
        Ok((action, campaign_id))
    }
}
