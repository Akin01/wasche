//! Raw-text formatter for `list_contact` (`contacts` and `groups` views).

use serde_json::Value;

use crate::tools::shared::banner;

pub fn format_contacts(value: &Value, total: usize, offset: usize) -> String {
    let items = value
        .get("contacts")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    if items.is_empty() {
        return [
            format!("=== Contacts (0 of {total}) ==="),
            "No contacts matched.".to_string(),
        ]
        .join("\n");
    }

    let mut lines = vec![format!("=== Contacts ({} of {total}) ===", items.len())];
    for c in items {
        let id = c.get("id").and_then(Value::as_str).unwrap_or("unknown");
        let name = c
            .get("full_name")
            .or_else(|| c.get("push_name"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or(id);
        let phone = c.get("phone_number").and_then(Value::as_str).unwrap_or("");
        let mut parts = vec![format!("Contact ID: {id}"), name.to_string()];
        if !phone.is_empty() {
            parts.push(phone.to_string());
        }
        if let Some(groups) = c.get("groups").and_then(Value::as_array) {
            let names: Vec<&str> = groups
                .iter()
                .filter_map(|g| g.get("name").and_then(Value::as_str))
                .collect();
            if !names.is_empty() {
                parts.push(format!("Groups: {}", names.join(", ")));
            }
        }
        lines.push(parts.join(" | "));
    }

    let next_offset = offset + items.len();
    if next_offset < total {
        lines.push(format!("Next offset: {next_offset}"));
    }
    lines.join("\n")
}

pub fn format_groups(value: &Value) -> String {
    let groups = value
        .get("groups")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if groups.is_empty() {
        return [
            banner("Contact Groups", Some(0)),
            "No custom contact groups exist yet.".to_string(),
        ]
        .join("\n");
    }
    let mut lines = vec![banner("Contact Groups", Some(groups.len()))];
    for g in groups {
        let id = g.get("id").and_then(Value::as_i64).unwrap_or(0);
        let name = g.get("name").and_then(Value::as_str).unwrap_or("unnamed");
        let count = g.get("member_count").and_then(Value::as_i64).unwrap_or(0);
        let mut line = format!("Group ID: {id} | {name} | Members: {count}");
        if let Some(color) = g.get("color").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            line.push_str(&format!(" | Color: {color}"));
        }
        lines.push(line);
    }
    lines.join("\n")
}
