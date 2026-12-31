//! Unit tests for `manage_campaign_audience`.

use super::args::ManageCampaignAudienceArgs;
use super::output::{format_counts, format_simple};

#[test]
fn validates_audience_attachment_and_sender_actions() {
    assert!(
        ManageCampaignAudienceArgs {
            action: "add_recipients".into(),
            campaign_id: "1".into(),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
    assert!(
        ManageCampaignAudienceArgs {
            action: "set_attachment_mode".into(),
            campaign_id: "1".into(),
            file_name: Some("doc.pdf".into()),
            send_as: Some("raw".into()),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
    assert!(
        ManageCampaignAudienceArgs {
            action: "add_sender".into(),
            campaign_id: "1".into(),
            account_id: Some("work".into()),
            ..Default::default()
        }
        .validate()
        .is_ok()
    );
}

#[test]
fn formats_audience_updates() {
    let counts = format_counts("add_recipients", 3, 18, 1);
    assert!(counts.contains("Added: 18 | Skipped (invalid): 1"));

    let sender = format_simple("add_sender", 3, "Sender account: work | Active pool: main,work");
    assert!(sender.contains("Active pool: main,work"));
}

#[test]
fn normalizes_string_jids_phones_and_objects() {
    let normalized = super::executor::normalize_recipient_items(&[
        serde_json::json!("919609741597@s.whatsapp.net"),
        serde_json::json!(" +917063082688 "),
        serde_json::json!({ "phone_number": "+62812", "name": "Maya" }),
    ]);
    assert_eq!(normalized[0], serde_json::json!({ "jid": "919609741597@s.whatsapp.net" }));
    assert_eq!(normalized[1], serde_json::json!({ "phone_number": "+917063082688" }));
    assert_eq!(
        normalized[2],
        serde_json::json!({ "phone_number": "+62812", "name": "Maya" })
    );
}
