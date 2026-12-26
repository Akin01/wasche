//! Flat arguments for `list_campaign`.

use rmcp::schemars::JsonSchema;
use serde::Deserialize;

use crate::tools::shared::{invalid_field, reject_unexpected, resolve_limit};

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "rmcp::schemars")]
pub struct ListCampaignArgs {
    /// What campaign data to return: campaigns, status, recipients, variables, runs, or logs.
    pub view: String,
    /// Campaign ID (numeric string). Required for status, recipients, variables, runs, and logs.
    pub campaign_id: Option<String>,
    /// Optional run ID (numeric string) to scope logs to one execution run.
    pub run_id: Option<String>,
    /// Optional status filter (campaigns, recipients, or logs view).
    pub status: Option<String>,
    /// Optional search query for recipients or logs.
    pub query: Option<String>,
    /// Maximum rows to return (recipients default: 50; logs default: 100).
    pub limit: Option<usize>,
    /// Number of rows to skip for paging (recipients view only). Defaults to 0.
    pub offset: Option<usize>,
    /// Optional sender account filter (campaigns view only).
    pub account_id: Option<String>,
}

pub fn parse_id(tool: &str, field: &str, raw: Option<&str>) -> Result<i64, String> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => s.parse::<i64>().map_err(|_| {
            invalid_field(
                tool,
                format!("Invalid {field} '{s}' (expected a numeric ID)."),
                None,
                Some("Pass the numeric ID returned by list_campaign."),
            )
        }),
        None => Err(invalid_field(
            tool,
            format!("Field '{field}' is required for this view."),
            None,
            None,
        )),
    }
}

/// Validated arguments returned by [`ListCampaignArgs::validate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValidatedListCampaignArgs<'a> {
    pub view: &'a str,
    pub campaign_id: Option<i64>,
    pub run_id: Option<i64>,
    pub limit: usize,
    pub offset: usize,
}

impl ListCampaignArgs {
    pub fn validate(&self) -> Result<ValidatedListCampaignArgs<'_>, String> {
        let view = self.view.trim();
        match view {
            "campaigns" => {
                reject_unexpected("list_campaign", "view", view, "campaign_id", &self.campaign_id)?;
                reject_unexpected("list_campaign", "view", view, "run_id", &self.run_id)?;
                reject_unexpected("list_campaign", "view", view, "query", &self.query)?;
                reject_unexpected("list_campaign", "view", view, "limit", &self.limit)?;
                reject_unexpected("list_campaign", "view", view, "offset", &self.offset)?;
                Ok(ValidatedListCampaignArgs {
                    view,
                    campaign_id: None,
                    run_id: None,
                    limit: 0,
                    offset: 0,
                })
            }
            "status" | "variables" | "runs" => {
                let cid = parse_id("list_campaign", "campaign_id", self.campaign_id.as_deref())?;
                reject_unexpected("list_campaign", "view", view, "run_id", &self.run_id)?;
                reject_unexpected("list_campaign", "view", view, "status", &self.status)?;
                reject_unexpected("list_campaign", "view", view, "query", &self.query)?;
                reject_unexpected("list_campaign", "view", view, "limit", &self.limit)?;
                reject_unexpected("list_campaign", "view", view, "offset", &self.offset)?;
                reject_unexpected("list_campaign", "view", view, "account_id", &self.account_id)?;
                Ok(ValidatedListCampaignArgs {
                    view,
                    campaign_id: Some(cid),
                    run_id: None,
                    limit: 0,
                    offset: 0,
                })
            }
            "recipients" => {
                let cid = parse_id("list_campaign", "campaign_id", self.campaign_id.as_deref())?;
                reject_unexpected("list_campaign", "view", view, "run_id", &self.run_id)?;
                reject_unexpected("list_campaign", "view", view, "account_id", &self.account_id)?;
                let limit = resolve_limit("list_campaign", self.limit, 50, None)?;
                Ok(ValidatedListCampaignArgs {
                    view,
                    campaign_id: Some(cid),
                    run_id: None,
                    limit,
                    offset: self.offset.unwrap_or(0),
                })
            }
            "logs" => {
                let cid = parse_id("list_campaign", "campaign_id", self.campaign_id.as_deref())?;
                let rid = match self.run_id.as_deref() {
                    Some(raw) if !raw.trim().is_empty() => Some(parse_id("list_campaign", "run_id", Some(raw))?),
                    _ => None,
                };
                reject_unexpected("list_campaign", "view", view, "offset", &self.offset)?;
                reject_unexpected("list_campaign", "view", view, "account_id", &self.account_id)?;
                let limit = resolve_limit("list_campaign", self.limit, 100, None)?;
                Ok(ValidatedListCampaignArgs {
                    view,
                    campaign_id: Some(cid),
                    run_id: rid,
                    limit,
                    offset: 0,
                })
            }
            other => Err(invalid_field(
                "list_campaign",
                format!("Unsupported view '{other}'."),
                None,
                Some("Use one of: campaigns, status, recipients, variables, runs, logs."),
            )),
        }
    }
}
