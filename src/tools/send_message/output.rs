//! Raw-text formatter for `send_message`.

use crate::tools::shared::banner;

pub fn format_accepted(
    account_id: &str,
    chat_id: &str,
    message_id: &str,
    reply_to: Option<&str>,
    attachment: Option<(&str, &str)>,
    caption: Option<&str>,
) -> String {
    let mut lines = vec![
        banner("Message Accepted", None),
        format!("Account ID: {account_id}"),
        format!("Chat ID: {chat_id}"),
        format!("Message ID: {message_id}"),
    ];
    if let Some(reply_id) = reply_to {
        lines.push(format!("Reply to: {reply_id}"));
    }
    if let Some((name, mode)) = attachment {
        lines.push(format!("Attachment: {name} ({mode})"));
        if let Some(cap) = caption {
            lines.push(format!("Caption: {cap}"));
        }
    }
    lines.join("\n")
}
