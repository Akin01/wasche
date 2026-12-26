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
