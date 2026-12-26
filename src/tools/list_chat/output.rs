//! Raw-text formatter for `list_chat`.

use serde_json::Value;

use crate::tools::shared::banner;

/// Formats Wasche's `ChatList` JSON payload into compact one-line rows.
pub fn format_chats(value: &Value, account_filter: Option<&str>) -> String {
    let chats = value
        .get("chats")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    if chats.is_empty() {
        let mut lines = vec![banner("Chats", Some(0))];
        if let Some(acc) = account_filter {
            lines.push(format!("Account ID: {acc}"));
        }
        lines.push("No chats matched.".to_string());
        lines.push("How to fix: Broaden query, omit kind, or call status to verify linked accounts.".to_string());
        return lines.join("\n");
    }

    let mut lines = vec![banner("Chats", Some(chats.len()))];
    if let Some(acc) = account_filter {
        lines.push(format!("Account ID: {acc}"));
    }

    for chat in chats {
        let kind = match chat.get("kind").and_then(Value::as_str) {
            Some("group") => "Group",
            _ => "Direct",
        };
        let jid = chat.get("jid").and_then(Value::as_str).unwrap_or("unknown");
        let title = chat
            .get("subject")
            .or_else(|| chat.get("name"))
            .or_else(|| chat.get("title"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or(jid);
        let unread = chat.get("unread_count").and_then(Value::as_i64).unwrap_or(0);
        let marked_unread = chat
            .get("marked_unread")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let msgs = chat.get("message_count").and_then(Value::as_i64).unwrap_or(0);

        let mut parts = vec![
            format!("Chat ID: {jid}"),
            title.to_string(),
            kind.to_string(),
        ];
        if account_filter.is_none()
            && let Some(acc) = chat.get("account_id").and_then(Value::as_str)
        {
            parts.push(format!("Account: {acc}"));
        }
        if kind == "Group" {
            if let Some(role) = chat.get("self_role").and_then(Value::as_str) {
                parts.push(format!("Role: {role}"));
            }
            if let Some(members) = chat.get("participant_count").and_then(Value::as_i64) {
                parts.push(format!("Members: {members}"));
            }
        }
        parts.push(format!("Unread: {unread}"));
        if marked_unread {
            parts.push("Marked unread".to_string());
        }
        parts.push(format!("Msgs: {msgs}"));
        lines.push(parts.join(" | "));
    }

    if let Some(errors) = value.get("refresh_errors").and_then(Value::as_array) {
        for err in errors {
            let acc = err.get("account_id").and_then(Value::as_str).unwrap_or("?");
            let msg = err.get("error").and_then(Value::as_str).unwrap_or("refresh failed");
            lines.push(format!("Warning: Could not refresh groups for {acc}: {msg}"));
        }
    }
    lines.join("\n")
}
