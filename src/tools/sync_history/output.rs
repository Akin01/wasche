//! Raw-text formatter for `sync_history`.

use serde_json::Value;

use crate::tools::shared::banner;

pub fn format_chat_sync(account_id: &str, chat_jid: &str, count: usize) -> String {
    [
        banner("History Sync Requested", None),
        format!("Account ID: {account_id}"),
        "Scope: chat".to_string(),
        format!("Chat ID: {chat_jid}"),
        format!("Requested: {count} messages"),
        "Next step: Check get_message for updated history_sync status.".to_string(),
    ]
    .join("\n")
}

pub fn format_full_sync(account_id: &str, value: &Value) -> String {
    let state = value.get("state").and_then(Value::as_str).unwrap_or("pending");
    let response = value.get("response").and_then(Value::as_str).unwrap_or("none");
    let received = value
        .get("messages_received")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let mut lines = vec![
        banner("Full History Sync", None),
        format!("Account ID: {account_id}"),
        "Scope: full".to_string(),
        format!("State: {state} | Response: {response} | Messages received: {received}"),
    ];
    if let Some(msg) = value.get("message").and_then(Value::as_str).filter(|s| !s.is_empty()) {
        lines.push(format!("Note: {msg}"));
    }
    lines.join("\n")
}
