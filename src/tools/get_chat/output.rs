//! Raw-text formatter for `get_chat`.

use serde_json::Value;

use crate::archive::{ChatKind, chat_kind};
use crate::tools::shared::banner;

pub fn format_chat_detail(
    account_id: &str,
    chat_jid: &str,
    value: &Value,
    include_members: bool,
) -> String {
    let is_group = chat_kind(chat_jid) == Some(ChatKind::Group)
        || value.get("kind").and_then(Value::as_str) == Some("group");

    if !is_group {
        let name = value
            .get("name")
            .or_else(|| value.get("contact_name"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or(chat_jid);
        let phone = value
            .get("phone_number")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        let unread = value.get("unread_count").and_then(Value::as_i64).unwrap_or(0);
        let msgs = value.get("message_count").and_then(Value::as_i64).unwrap_or(0);
        return [
            banner("Direct Chat", None),
            format!("Account ID: {account_id}"),
            format!("Chat ID: {chat_jid}"),
            format!("Name: {name}"),
            format!("Phone: {phone}"),
            format!("Unread: {unread} | Stored messages: {msgs}"),
        ]
        .join("\n");
    }

    let title = value
        .get("subject")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or(chat_jid);
    let mut lines = vec![
        banner("Group Chat", None),
        format!("Account ID: {account_id}"),
        format!("Chat ID: {chat_jid}"),
        format!("Title: {title}"),
    ];
    if let Some(desc) = value.get("description").and_then(Value::as_str).filter(|s| !s.is_empty()) {
        lines.push(format!("Description: {desc}"));
    }
    if let Some(creator) = value.get("creator").and_then(Value::as_str).filter(|s| !s.is_empty()) {
        lines.push(format!("Creator: {creator}"));
    }
    let role = value.get("self_role").and_then(Value::as_str).unwrap_or("unknown");
    let can_send = value.get("can_send").and_then(Value::as_bool).unwrap_or(true);
    let announce = value.get("is_announcement").and_then(Value::as_bool).unwrap_or(false);
    let locked = value.get("is_locked").and_then(Value::as_bool).unwrap_or(false);
    let ephem = value
        .get("ephemeral_secs")
        .and_then(Value::as_i64)
        .filter(|&s| s > 0)
        .map(|s| format!("{s}s"))
        .unwrap_or_else(|| "Off".to_string());
    lines.push(format!(
        "Your role: {role} | Can send: {} | Announcement only: {} | Locked: {} | Disappearing: {ephem}",
        if can_send { "Yes" } else { "No" },
        if announce { "Yes" } else { "No" },
        if locked { "Yes" } else { "No" }
    ));

    if include_members {
        let members = value
            .get("members")
            .or_else(|| value.get("participants"))
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        lines.push(format!("Members ({}):", members.len()));
        for member in members {
            let jid = member.get("jid").and_then(Value::as_str).unwrap_or("unknown");
            let name = member
                .get("name")
                .or_else(|| member.get("display_name"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or(jid);
            let mrole = member.get("role").and_then(Value::as_str).unwrap_or("member");
            lines.push(format!("Member ID: {jid} | {name} | {mrole}"));
        }
    }
    lines.join("\n")
}
