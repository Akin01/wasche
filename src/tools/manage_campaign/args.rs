//! Flat arguments for `manage_campaign`.

use rmcp::schemars::JsonSchema;
use serde::Deserialize;

use crate::tools::list_campaign::args::parse_id;
use crate::tools::shared::{invalid_field, reject_unexpected, require_nonblank};

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "rmcp::schemars")]
pub struct ManageCampaignArgs {
    /// Action: create, pause, resume, abort, delete, rerun, retry_failed, resend_aborted, send_new, rename, duplicate, update_template, or update_delay.
    pub action: String,
    /// Target campaign ID (numeric string). Required for every action except create.
    pub campaign_id: Option<String>,
    /// Campaign name. Required for create and rename; optional for duplicate.
    pub name: Option<String>,
    /// Message template body. Required for create and update_template.
    pub template: Option<String>,
    /// Initial recipient objects (create only).
    pub recipients: Option<Vec<serde_json::Value>>,
    /// Optional initial attachment path (create only).
    pub attachment_path: Option<String>,
    /// Optional attachment mode for create: media or document.
    pub send_as: Option<String>,
    /// Optional ISO-8601 or Unix timestamp schedule (create only).
    pub scheduled_at: Option<i64>,
    /// Minimum anti-ban jitter delay in seconds (create and update_delay).
    pub min_delay_secs: Option<i64>,
    /// Maximum anti-ban jitter delay in seconds (create and update_delay).
    pub max_delay_secs: Option<i64>,
    /// Copy recipients reset to queued (duplicate only).
    pub include_recipients: Option<bool>,
    /// Primary sender account ID (create only).
    pub account_id: Option<String>,
    /// Sender account IDs for multi-sender pooling (create only).
    pub account_ids: Option<Vec<String>>,
}

impl ManageCampaignArgs {
    pub fn validate(&self) -> Result<(&str, Option<i64>), String> {
        let action = self.action.trim();
        match action {
            "create" => {
                reject_unexpected("manage_campaign", "action", action, "campaign_id", &self.campaign_id)?;
                reject_unexpected("manage_campaign", "action", action, "include_recipients", &self.include_recipients)?;
                require_nonblank("manage_campaign", "name", self.name.as_deref(), "Pass name for the new campaign.")?;
                require_nonblank("manage_campaign", "template", self.template.as_deref(), "Pass template with the message text.")?;
                if let (Some(min), Some(max)) = (self.min_delay_secs, self.max_delay_secs)
                    && (min < 0 || max < min)
                {
                    return Err(invalid_field(
                        "manage_campaign",
                        format!("Invalid delay range ({min}s - {max}s)."),
                        None,
                        Some("Ensure 0 <= min_delay_secs <= max_delay_secs."),
                    ));
                }
                Ok((action, None))
            }
            "pause" | "resume" | "abort" | "delete" | "rerun" | "retry_failed" | "resend_aborted" | "send_new" => {
                let cid = parse_id("manage_campaign", "campaign_id", self.campaign_id.as_deref())?;
                reject_unexpected("manage_campaign", "action", action, "template", &self.template)?;
                reject_unexpected("manage_campaign", "action", action, "recipients", &self.recipients)?;
                reject_unexpected("manage_campaign", "action", action, "min_delay_secs", &self.min_delay_secs)?;
                reject_unexpected("manage_campaign", "action", action, "max_delay_secs", &self.max_delay_secs)?;
                reject_unexpected("manage_campaign", "action", action, "include_recipients", &self.include_recipients)?;
                Ok((action, Some(cid)))
            }
            "rename" => {
                let cid = parse_id("manage_campaign", "campaign_id", self.campaign_id.as_deref())?;
                require_nonblank("manage_campaign", "name", self.name.as_deref(), "Pass name with the new campaign name.")?;
                Ok((action, Some(cid)))
            }
            "duplicate" => {
                let cid = parse_id("manage_campaign", "campaign_id", self.campaign_id.as_deref())?;
                if self.include_recipients.is_none() {
                    return Err(invalid_field(
                        "manage_campaign",
                        "duplicate requires include_recipients (true or false).",
                        None,
                        None,
                    ));
                }
                Ok((action, Some(cid)))
            }
            "update_template" => {
                let cid = parse_id("manage_campaign", "campaign_id", self.campaign_id.as_deref())?;
                require_nonblank("manage_campaign", "template", self.template.as_deref(), "Pass template with the replacement message body.")?;
                Ok((action, Some(cid)))
            }
            "update_delay" => {
                let cid = parse_id("manage_campaign", "campaign_id", self.campaign_id.as_deref())?;
                let (Some(min), Some(max)) = (self.min_delay_secs, self.max_delay_secs) else {
                    return Err(invalid_field(
                        "manage_campaign",
                        "update_delay requires both min_delay_secs and max_delay_secs.",
                        None,
                        None,
                    ));
                };
                if min < 0 || max < min {
                    return Err(invalid_field(
                        "manage_campaign",
                        format!("Invalid delay range ({min}s - {max}s)."),
                        None,
                        Some("Ensure 0 <= min_delay_secs <= max_delay_secs."),
                    ));
                }
                Ok((action, Some(cid)))
            }
            other => Err(invalid_field(
                "manage_campaign",
                format!("Unsupported action '{other}'."),
                None,
                Some("Use one of: create, pause, resume, abort, delete, rerun, retry_failed, resend_aborted, send_new, rename, duplicate, update_template, update_delay."),
            )),
        }
    }
}
