//! Unit tests for `manage_campaign`.

use super::args::ManageCampaignArgs;
use super::output::{format_created, format_simple};

#[test]
fn validates_campaign_actions_and_delay_bounds() {
    assert!(
        ManageCampaignArgs {
            action: "create".into(),
            name: Some("Promo".into()),
            template: Some("Hi {name}".into()),
            min_delay_secs: Some(30),
            max_delay_secs: Some(10),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
    assert!(
        ManageCampaignArgs {
            action: "pause".into(),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
    assert!(
        ManageCampaignArgs {
            action: "duplicate".into(),
            campaign_id: Some("1".into()),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
    assert_eq!(
        ManageCampaignArgs {
            action: "update_delay".into(),
            campaign_id: Some("1".into()),
            min_delay_secs: Some(10),
            max_delay_secs: Some(30),
            ..Default::default()
        }
        .validate()
        .unwrap(),
        ("update_delay", Some(1))
    );
}

#[test]
fn formats_campaign_updates() {
    let created = format_created(3, "January Launch", "main", 85, 8, 20);
    assert!(created.contains("Campaign ID: 3"));
    assert!(created.contains("Delay: 8-20s"));

    let paused = format_simple("pause", 3, "Applied.");
    assert!(paused.contains("Action: pause"));
}
