//! Raw-text formatter for `delete_message`.

use serde_json::Value;

use crate::tools::shared::banner;

pub fn format_deleted(
    account_id: &str,
    chat_id: &str,
    message_id: &str,
    scope: &str,
    value: &Value,
) -> String {
    let mut lines = vec![
        banner("Message Deleted", None),
        format!("Account ID: {account_id}"),
        format!("Chat ID: {chat_id}"),
        format!("Message ID: {message_id}"),
        format!("Scope: {scope}"),
    ];
    if let Some(author) = value
        .get("message")
        .and_then(|m| m.get("deleted"))
        .and_then(Value::as_str)
    {
        lines.push(format!("Deleted as: {author}"));
    } else if let Some(row_id) = value.get("removed").and_then(Value::as_i64) {
        lines.push(format!("Removed archive row: {row_id}"));
    }
    lines.join("\n")
}
