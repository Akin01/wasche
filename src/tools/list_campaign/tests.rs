//! Unit tests for `list_campaign`.

use serde_json::json;

use super::args::ListCampaignArgs;
use super::output::{format_campaigns, format_logs, format_recipients, format_variables};

#[test]
fn validates_view_specific_fields() {
    assert!(
        ListCampaignArgs {
            view: "campaigns".into(),
            campaign_id: Some("1".into()),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
    assert!(
        ListCampaignArgs {
            view: "status".into(),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
    let recs_args = ListCampaignArgs {
        view: "recipients".into(),
        campaign_id: Some("7".into()),
        ..Default::default()
    };
    let recs = recs_args.validate().unwrap();
    assert_eq!((recs.campaign_id, recs.limit, recs.offset), (Some(7), 50, 0));

    let logs_args = ListCampaignArgs {
        view: "logs".into(),
        campaign_id: Some("7".into()),
        run_id: Some("3".into()),
        ..Default::default()
    };
    let logs = logs_args.validate().unwrap();
    assert_eq!((logs.run_id, logs.limit), (Some(3), 100));
}

#[test]
fn formats_campaign_views_cleanly() {
    let camps = format_campaigns(&json!([
        { "id": 1, "name": "Promo", "status": "running", "sent_count": 45, "total_count": 120, "failed_count": 2 }
    ]));
    assert!(camps.contains("=== Campaigns (1) ==="));
    assert!(camps.contains("Sent: 45/120 | Failed: 2"));

    let recs = format_recipients(
        1,
        &json!([{ "id": 10, "display_name": "Maya", "phone_number": "+6281", "status": "queued", "is_new": true }]),
        Some(5),
        0,
        true,
    );
    assert!(recs.contains("=== Campaign Recipients (1 of 5) ==="));
    assert!(recs.contains("New: Yes"));
    assert!(recs.contains("Next offset: 1"));

    // When backend returns a bare page without a total, probe result drives `Next offset`.
    let paged = format_recipients(
        1,
        &json!([{ "id": 11, "display_name": "Alex", "phone_number": "+6282", "status": "queued" }]),
        None,
        50,
        true,
    );
    assert!(paged.contains("=== Campaign Recipients (1) ==="));
    assert!(!paged.contains("1 of 1"));
    assert!(paged.contains("Next offset: 51"));

    let last = format_recipients(
        1,
        &json!([{ "id": 12, "display_name": "Sam", "phone_number": "+6283", "status": "queued" }]),
        None,
        50,
        false,
    );
    assert!(!last.contains("Next offset:"));

    let vars = format_variables(1, &["invoice_no".into()]);
    assert!(vars.contains("{invoice_no}"));

    let logs = format_logs(1, Some(3), &json!([]));
    assert!(logs.contains("No delivery logs matched."));
}
