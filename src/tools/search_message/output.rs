//! Raw-text formatter for `search_message`.

use serde_json::Value;

use crate::archive::{SNIPPET_MATCH_END, SNIPPET_MATCH_START};
use crate::tools::shared::{banner, format_timestamp_ms, quote_body};

pub fn format_hits(query: &str, sort: &str, scope: &str, value: &Value, offset: usize) -> String {
    let hits = value
        .get("hits")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    if hits.is_empty() {
        return [
            banner("Search Results", Some(0)),
            format!("Query: {query} | Sort: {sort} | Scope: {scope}"),
            "No matching messages found in local history.".to_string(),
            "How to fix: Broaden the query or use sync_history to pull older messages from the phone.".to_string(),
        ]
        .join("\n");
    }

    let mut lines = vec![
        banner("Search Results", Some(hits.len())),
        format!("Query: {query} | Sort: {sort} | Scope: {scope}"),
    ];
    for hit in hits {
        let jid = hit.get("chat_jid").and_then(Value::as_str).unwrap_or("?");
        let title = hit
            .get("chat_title")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(|t| format!(" ({t})"))
            .unwrap_or_default();
        let msg_id = hit.get("message_id").and_then(Value::as_str).unwrap_or("?");
        let sender = if hit.get("from_me").and_then(Value::as_bool).unwrap_or(false) {
            "You"
        } else {
            hit.get("sender_name")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or("Unknown")
        };
        let ts = hit.get("timestamp_ms").and_then(Value::as_i64).unwrap_or(0);
        let account = hit
            .get("account_id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(|a| format!("Account: {a} | "))
            .unwrap_or_default();
        lines.push(format!(
            "{account}Chat ID: {jid}{title} | Message ID: {msg_id} | {sender} | {}",
            format_timestamp_ms(ts)
        ));
        if let Some(snippet) = hit.get("snippet").and_then(Value::as_str) {
            let formatted = snippet.replace([SNIPPET_MATCH_START, SNIPPET_MATCH_END], "**");
            lines.push(quote_body(&formatted));
        }
    }

    if value.get("has_more").and_then(Value::as_bool).unwrap_or(false) {
        lines.push(format!("Next offset: {}", offset + hits.len()));
    }
    lines.join("\n")
}
