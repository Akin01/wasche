//! Raw-text formatter for `update_message`.

use crate::tools::shared::{banner, format_timestamp_ms, quote_body};

pub fn format_edited(
    account_id: &str,
    chat_id: &str,
    message_id: &str,
    text: &str,
    edited_ms: Option<i64>,
) -> String {
    let mut lines = vec![
        banner("Message Updated", None),
        format!("Account ID: {account_id}"),
        format!("Chat ID: {chat_id}"),
        format!("Message ID: {message_id}"),
        "Action: edit".to_string(),
    ];
    if let Some(ms) = edited_ms {
        lines.push(format!("Edited at: {}", format_timestamp_ms(ms)));
    }
    lines.push(quote_body(text));
    lines.join("\n")
}

pub fn format_action(
    account_id: &str,
    chat_id: &str,
    message_id: &str,
    action: &str,
    emoji: Option<&str>,
    pin_duration_secs: Option<u64>,
) -> String {
    let mut lines = vec![
        banner("Message Updated", None),
        format!("Account ID: {account_id}"),
        format!("Chat ID: {chat_id}"),
        format!("Message ID: {message_id}"),
        format!("Action: {action}"),
    ];
    match action {
        "react" => {
            if let Some(e) = emoji {
                lines.push(format!("Emoji: {e}"));
            }
        }
        "unreact" => lines.push("Reaction: Removed".to_string()),
        "star" => lines.push("Starred: Yes".to_string()),
        "unstar" => lines.push("Starred: No".to_string()),
        "pin" => lines.push(format!(
            "Pinned: Yes (Duration: {} seconds)",
            pin_duration_secs.unwrap_or(604_800)
        )),
        "unpin" => lines.push("Pinned: No".to_string()),
        _ => {}
    }
    lines.join("\n")
}
