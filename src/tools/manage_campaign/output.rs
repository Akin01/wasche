//! Raw-text formatter for `manage_campaign`.

use crate::tools::shared::banner;

pub fn format_created(
    campaign_id: i64,
    name: &str,
    senders: &str,
    recipients: usize,
    min_d: i64,
    max_d: i64,
) -> String {
    [
        banner("Campaign Updated", None),
        "Action: create".to_string(),
        format!("Campaign ID: {campaign_id}"),
        format!("Name: {name}"),
        format!("Senders: {senders} | Recipients: {recipients} | Delay: {min_d}-{max_d}s"),
    ]
    .join("\n")
}

pub fn format_simple(action: &str, campaign_id: i64, detail: &str) -> String {
    [
        banner("Campaign Updated", None),
        format!("Action: {action}"),
        format!("Campaign ID: {campaign_id}"),
        detail.to_string(),
    ]
    .join("\n")
}
