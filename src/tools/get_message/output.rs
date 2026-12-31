//! Raw-text formatter for `get_message`.

use serde_json::Value;

use crate::tools::shared::{banner, format_timestamp_ms, quote_body};

pub fn format_messages(chat_jid: &str, value: &Value) -> String {
    let messages = value
        .get("messages")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    let sync_note = value.get("history_sync").and_then(|sync| {
        if sync.is_null() {
            return None;
        }
        let status = sync.get("status").and_then(Value::as_str).unwrap_or("pending");
        let received = sync.get("received").and_then(Value::as_i64).unwrap_or(0);
        Some(format!("History sync: {status} (received: {received})"))
    });

    if messages.is_empty() {
        let mut lines = vec![banner("Messages", Some(0))];
        lines.push(match sync_note {
            Some(s) => format!("Chat ID: {chat_jid} | {s}"),
            None => format!("Chat ID: {chat_jid}"),
        });
        lines.push("No stored messages found for this chat.".to_string());
        return lines.join("\n");
    }

    let anchor_id = value.get("anchor_id").and_then(Value::as_i64);
    let mut lines = vec![banner("Messages", Some(messages.len()))];
    lines.push(match sync_note {
        Some(s) => format!("Chat ID: {chat_jid} | {s}"),
        None => format!("Chat ID: {chat_jid}"),
    });

    let mut oldest_ms: Option<i64> = None;
    for msg in messages {
        let id = msg.get("message_id").and_then(Value::as_str).unwrap_or("?");
        let row_id = msg.get("id").and_then(Value::as_i64);
        let ts_ms = msg.get("timestamp_ms").and_then(Value::as_i64).unwrap_or(0);
        oldest_ms = Some(oldest_ms.map_or(ts_ms, |prev| prev.min(ts_ms)));

        let from_me = msg.get("from_me").and_then(Value::as_bool).unwrap_or(false);
        let sender = if from_me {
            match msg.get("status").and_then(Value::as_str) {
                Some(st) => format!("You ({st})"),
                None => "You".to_string(),
            }
        } else {
            msg.get("sender_name")
                .or_else(|| msg.get("push_name"))
                .or_else(|| msg.get("sender_phone"))
                .or_else(|| msg.get("sender_jid"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or("Unknown")
                .to_string()
        };

        let mut meta = format!(
            "{} | {sender} | Message ID: {id}",
            format_timestamp_ms(ts_ms)
        );
        if msg.get("hd").and_then(Value::as_bool).unwrap_or(false) {
            meta.push_str(" | HD");
        }
        if msg.get("edited_ms").is_some_and(|v| !v.is_null()) {
            meta.push_str(" | Edited");
        }
        if anchor_id.is_some() && anchor_id == row_id {
            meta.push_str(" | Anchor");
        }
        lines.push(meta);

        if let Some(deleted) = msg.get("deleted").and_then(Value::as_str) {
            lines.push(quote_body(&format!("[Deleted by {deleted}]")));
        } else if let Some(body) = msg.get("body").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            lines.push(quote_body(body));
        } else if let Some(kind) = msg.get("kind").and_then(Value::as_str) {
            let file = msg
                .get("file_name")
                .and_then(Value::as_str)
                .map(|f| format!(": {f}"))
                .unwrap_or_default();
            lines.push(quote_body(&format!("[{kind}{file}]")));
        }
    }

    let has_more_before = value
        .get("has_more_before")
        .or_else(|| value.get("has_more"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if has_more_before
        && let Some(ms) = oldest_ms
    {
        lines.push(format!("Next before_ms: {ms}"));
    }
    lines.join("\n")
}
