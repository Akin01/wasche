//! Raw-text formatter for `list_campaign`.

use serde_json::Value;

use crate::tools::shared::banner;

pub fn format_campaigns(value: &Value) -> String {
    let list = value
        .as_array()
        .or_else(|| value.get("campaigns").and_then(Value::as_array))
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if list.is_empty() {
        return [
            banner("Campaigns", Some(0)),
            "No campaigns found.".to_string(),
        ]
        .join("\n");
    }
    let mut lines = vec![banner("Campaigns", Some(list.len()))];
    for c in list {
        let id = c.get("id").and_then(Value::as_i64).unwrap_or(0);
        let name = c.get("name").and_then(Value::as_str).unwrap_or("Unnamed");
        let status = c.get("status").and_then(Value::as_str).unwrap_or("unknown");
        let sent = c.get("sent_count").and_then(Value::as_i64).unwrap_or(0);
        let total = c.get("total_count").and_then(Value::as_i64).unwrap_or(0);
        let failed = c.get("failed_count").and_then(Value::as_i64).unwrap_or(0);
        lines.push(format!(
            "Campaign ID: {id} | {name} | Status: {status} | Sent: {sent}/{total} | Failed: {failed}"
        ));
    }
    lines.join("\n")
}

pub fn format_status(value: &Value) -> String {
    let c = value.get("campaign").unwrap_or(value);
    let id = c.get("id").and_then(Value::as_i64).unwrap_or(0);
    let name = c.get("name").and_then(Value::as_str).unwrap_or("Unnamed");
    let status = c.get("status").and_then(Value::as_str).unwrap_or("unknown");
    let sent = c.get("sent_count").and_then(Value::as_i64).unwrap_or(0);
    let total = c.get("total_count").and_then(Value::as_i64).unwrap_or(0);
    let failed = c.get("failed_count").and_then(Value::as_i64).unwrap_or(0);
    let min_d = c.get("min_delay_secs").and_then(Value::as_i64).unwrap_or(0);
    let max_d = c.get("max_delay_secs").and_then(Value::as_i64).unwrap_or(0);
    [
        banner("Campaign Status", None),
        format!("Campaign ID: {id} | {name}"),
        format!("Status: {status} | Sent: {sent}/{total} | Failed: {failed} | Delay: {min_d}-{max_d}s"),
    ]
    .join("\n")
}

pub fn format_recipients(
    campaign_id: i64,
    value: &Value,
    total: Option<usize>,
    offset: usize,
    has_more: bool,
) -> String {
    let list = value
        .as_array()
        .or_else(|| value.get("recipients").and_then(Value::as_array))
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let header_count = match total {
        Some(t) => format!("{} of {t}", list.len()),
        None => list.len().to_string(),
    };
    if list.is_empty() {
        return [
            format!("=== Campaign Recipients ({header_count}) ==="),
            format!("Campaign ID: {campaign_id}"),
            "No recipients matched.".to_string(),
        ]
        .join("\n");
    }
    let mut lines = vec![
        format!("=== Campaign Recipients ({header_count}) ==="),
        format!("Campaign ID: {campaign_id}"),
    ];
    for r in list {
        let id = r.get("id").and_then(Value::as_i64).unwrap_or(0);
        let name = r.get("display_name").and_then(Value::as_str).unwrap_or("Unnamed");
        let phone = r.get("phone_number").and_then(Value::as_str).unwrap_or("");
        let status = r.get("status").and_then(Value::as_str).unwrap_or("queued");
        let is_new = r.get("is_new").and_then(Value::as_bool).unwrap_or(false);
        let mut line = format!("Recipient ID: {id} | {name} | {phone} | Status: {status}");
        if is_new {
            line.push_str(" | New: Yes");
        }
        lines.push(line);
    }
    let next = offset + list.len();
    if has_more || total.is_some_and(|t| next < t) {
        lines.push(format!("Next offset: {next}"));
    }
    lines.join("\n")
}

pub fn format_variables(campaign_id: i64, custom_fields: &[String]) -> String {
    let builtins = "{name}, {first_name}, {phone}, {jid}, {sender_name}, {sender_first_name}, {device_name}";
    let custom = if custom_fields.is_empty() {
        "none".to_string()
    } else {
        custom_fields.iter().map(|k| format!("{{{k}}}")).collect::<Vec<_>>().join(", ")
    };
    [
        banner("Campaign Variables", None),
        format!("Campaign ID: {campaign_id}"),
        format!("Built-in: {builtins}"),
        format!("Imported: {custom}"),
    ]
    .join("\n")
}

pub fn format_runs(campaign_id: i64, value: &Value) -> String {
    let list = value
        .as_array()
        .or_else(|| value.get("runs").and_then(Value::as_array))
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if list.is_empty() {
        return [
            banner("Campaign Runs", Some(0)),
            format!("Campaign ID: {campaign_id}"),
            "No execution runs recorded yet.".to_string(),
        ]
        .join("\n");
    }
    let mut lines = vec![
        banner("Campaign Runs", Some(list.len())),
        format!("Campaign ID: {campaign_id}"),
    ];
    for run in list {
        let id = run.get("id").and_then(Value::as_i64).unwrap_or(0);
        let num = run.get("run_number").and_then(Value::as_i64).unwrap_or(0);
        let status = run.get("status").and_then(Value::as_str).unwrap_or("unknown");
        let sent = run.get("sent_count").and_then(Value::as_i64).unwrap_or(0);
        let failed = run.get("failed_count").and_then(Value::as_i64).unwrap_or(0);
        lines.push(format!("Run ID: {id} | Run #{num} | Status: {status} | Sent: {sent} | Failed: {failed}"));
    }
    lines.join("\n")
}

pub fn format_logs(campaign_id: i64, run_id: Option<i64>, value: &Value) -> String {
    let list = value
        .as_array()
        .or_else(|| value.get("logs").and_then(Value::as_array))
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if list.is_empty() {
        return [
            banner("Delivery Logs", Some(0)),
            match run_id {
                Some(r) => format!("Campaign ID: {campaign_id} | Run ID: {r}"),
                None => format!("Campaign ID: {campaign_id}"),
            },
            "No delivery logs matched.".to_string(),
        ]
        .join("\n");
    }
    let mut lines = vec![
        banner("Delivery Logs", Some(list.len())),
        match run_id {
            Some(r) => format!("Campaign ID: {campaign_id} | Run ID: {r}"),
            None => format!("Campaign ID: {campaign_id}"),
        },
    ];
    for log in list {
        let phone = log.get("phone_number").and_then(Value::as_str).unwrap_or("?");
        let status = log.get("status").and_then(Value::as_str).unwrap_or("?");
        let msg_id = log.get("message_id").and_then(Value::as_str).unwrap_or("-");
        let err = log
            .get("error_reason")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(|e| format!(" | Error: {e}"))
            .unwrap_or_default();
        lines.push(format!("{phone} | Status: {status} | Message ID: {msg_id}{err}"));
    }
    lines.join("\n")
}
