//! Raw-text formatter for `manage_contact`.

use crate::tools::shared::banner;

pub fn format_simple(title: &str, action: &str, detail: &str) -> String {
    [
        banner(title, None),
        format!("Action: {action}"),
        detail.to_string(),
    ]
    .join("\n")
}

pub fn format_avatar(contact_id: &str, url: Option<&str>) -> String {
    let mut lines = vec![
        banner("Contact Avatar", None),
        format!("Contact ID: {contact_id}"),
    ];
    match url {
        Some(u) => lines.push(format!("Avatar URL: {u}")),
        None => lines.push("Avatar URL: Not set or unavailable".to_string()),
    }
    lines.join("\n")
}

pub fn format_updated(contact_id: &str, name: &str) -> String {
    [
        banner("Contact Updated", None),
        "Action: update".to_string(),
        format!("Contact ID: {contact_id}"),
        format!("Name: {name}"),
    ]
    .join("\n")
}

pub fn format_import(imported: usize, skipped: usize, group: Option<&str>) -> String {
    let mut lines = vec![
        banner("Contacts Imported", None),
        "Action: import".to_string(),
        format!("Imported: {imported} | Skipped (invalid): {skipped}"),
    ];
    if let Some(g) = group {
        lines.push(format!("Group: {g}"));
    }
    lines.join("\n")
}

pub fn format_batch(title: &str, action: &str, changed: usize, unresolved: &[String]) -> String {
    let mut lines = vec![
        banner(title, None),
        format!("Action: {action}"),
        format!("Changed: {changed} | Unresolved: {}", unresolved.len()),
    ];
    if !unresolved.is_empty() {
        lines.push(format!("Unresolved IDs: {}", unresolved.join(", ")));
    }
    lines.join("\n")
}

pub fn format_group_members(action: &str, group_id: i64, changed: usize, unresolved: &[String]) -> String {
    let mut lines = vec![
        banner("Contact Group Updated", None),
        format!("Action: {action}"),
        format!("Group ID: {group_id}"),
        format!("Changed: {changed} | Unresolved: {}", unresolved.len()),
    ];
    if !unresolved.is_empty() {
        lines.push(format!("Unresolved IDs: {}", unresolved.join(", ")));
    }
    lines.join("\n")
}
