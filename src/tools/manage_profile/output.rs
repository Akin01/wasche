//! Raw-text formatter for `manage_profile`.

use crate::tools::shared::banner;
use crate::whatsapp::ProfileSummary;

pub fn format_profile(summary: &ProfileSummary) -> String {
    let photo = match summary.photo_status.as_str() {
        "set" => "Set",
        "not_set" => "Not set",
        _ => "unknown",
    };
    [
        banner("Profile", None),
        format!("Account ID: {}", summary.account_id),
        format!(
            "Display name: {}",
            summary.display_name.as_deref().unwrap_or("unknown")
        ),
        format!("About: {}", summary.about.as_deref().unwrap_or("unknown")),
        format!("Photo: {photo}"),
    ]
    .join("\n")
}

pub fn format_updated(action: &str, summary: &ProfileSummary) -> String {
    let mut lines = vec![
        banner("Profile Updated", None),
        format!("Account ID: {}", summary.account_id),
        format!("Action: {action}"),
    ];
    match action {
        "set_name" => lines.push(format!(
            "Display name: {}",
            summary.display_name.as_deref().unwrap_or("unknown")
        )),
        "set_about" => lines.push(format!(
            "About: {}",
            summary.about.as_deref().unwrap_or("unknown")
        )),
        "set_photo" => lines.push("Photo: Set".to_string()),
        "remove_photo" => lines.push("Photo: Not set".to_string()),
        _ => {}
    }
    lines.join("\n")
}
