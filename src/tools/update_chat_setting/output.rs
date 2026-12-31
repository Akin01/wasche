//! Raw-text formatter for `update_chat_setting`.

use serde_json::Value;

use crate::tools::shared::banner;

pub fn format_read_state(account_id: &str, chat_jid: &str, action: &str, value: &Value) -> String {
    let unread = value.get("unread_count").and_then(Value::as_i64).unwrap_or(0);
    let marked_unread = value
        .get("marked_unread")
        .and_then(Value::as_bool)
        .unwrap_or(action == "mark_unread");
    let mut detail = format!(
        "Unread: {unread} | Marked unread: {}",
        if marked_unread { "Yes" } else { "No" }
    );
    if let Some(sent) = value.get("receipts_sent").and_then(Value::as_u64) {
        detail.push_str(&format!(" | Receipts sent: {sent}"));
    }
    [
        banner("Chat Updated", None),
        format!("Account ID: {account_id}"),
        format!("Chat ID: {chat_jid}"),
        format!("Action: {action}"),
        detail,
    ]
    .join("\n")
}

pub fn format_setting(
    account_id: &str,
    chat_jid: &str,
    action: &str,
    duration_seconds: Option<u64>,
) -> String {
    let mut lines = vec![
        banner("Chat Updated", None),
        format!("Account ID: {account_id}"),
        format!("Chat ID: {chat_jid}"),
        format!("Action: {action}"),
    ];
    match action {
        "mute" => match duration_seconds {
            Some(secs) => lines.push(format!("Muted: Yes | Duration: {secs} seconds")),
            None => lines.push("Muted: Yes | Duration: Indefinite".to_string()),
        },
        "unmute" => lines.push("Muted: No".to_string()),
        "archive" => lines.push("Archived: Yes".to_string()),
        "unarchive" => lines.push("Archived: No".to_string()),
        "pin" => lines.push("Pinned: Yes".to_string()),
        "unpin" => lines.push("Pinned: No".to_string()),
        "set_disappearing" => match duration_seconds {
            Some(0) => lines.push("Disappearing: Off".to_string()),
            Some(secs) => lines.push(format!("Disappearing: {secs} seconds")),
            None => {}
        },
        _ => {}
    }
    lines.join("\n")
}
