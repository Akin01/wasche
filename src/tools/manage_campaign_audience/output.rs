//! Raw-text formatter for `manage_campaign_audience`.

use crate::tools::shared::banner;

pub fn format_counts(action: &str, campaign_id: i64, added: usize, skipped: usize) -> String {
    [
        banner("Campaign Audience Updated", None),
        format!("Action: {action}"),
        format!("Campaign ID: {campaign_id}"),
        format!("Added: {added} | Skipped (invalid): {skipped}"),
    ]
    .join("\n")
}

pub fn format_simple(action: &str, campaign_id: i64, detail: &str) -> String {
    [
        banner("Campaign Audience Updated", None),
        format!("Action: {action}"),
        format!("Campaign ID: {campaign_id}"),
        detail.to_string(),
    ]
    .join("\n")
}
