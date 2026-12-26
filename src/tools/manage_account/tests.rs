//! Unit tests for `manage_account`.

use super::args::{ManageAccountArgs, ValidatedAccountRequest};
use super::output::{format_pair_code, format_qr, format_renamed, format_simple};
use crate::whatsapp::QrInfo;

#[test]
fn validates_action_specific_fields_and_bounds() {
    assert!(matches!(
        ManageAccountArgs {
            action: "add".into(),
            account_id: Some("sales".into()),
            link_history_days: Some(730),
            ..Default::default()
        }
        .validate()
        .unwrap(),
        ValidatedAccountRequest::Add {
            account_id: "sales",
            link_history_days: Some(730),
        }
    ));

    // Rejects invalid link_history_days
    assert!(
        ManageAccountArgs {
            action: "add".into(),
            account_id: Some("sales".into()),
            link_history_days: Some(0),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
    assert!(
        ManageAccountArgs {
            action: "add".into(),
            account_id: Some("sales".into()),
            link_history_days: Some(3651),
            ..Default::default()
        }
        .validate()
        .is_err()
    );

    // Rejects unexpected phone_number on add
    let err = ManageAccountArgs {
        action: "add".into(),
        account_id: Some("sales".into()),
        phone_number: Some("+628123456789".into()),
        ..Default::default()
    }
    .validate()
    .unwrap_err();
    assert!(err.contains("phone_number"));

    // Rejects rename to identical ID
    assert!(
        ManageAccountArgs {
            action: "rename".into(),
            account_id: Some("main".into()),
            new_account_id: Some("main".into()),
            ..Default::default()
        }
        .validate()
        .is_err()
    );

    // Pair code requires phone_number and allows omitting account_id
    assert!(matches!(
        ManageAccountArgs {
            action: "pair_code".into(),
            phone_number: Some("+628123456789".into()),
            ..Default::default()
        }
        .validate()
        .unwrap(),
        ValidatedAccountRequest::PairCode {
            account_id: None,
            phone_number: "+628123456789",
        }
    ));
}

#[test]
fn formats_account_outputs_cleanly() {
    let pair = format_pair_code("main", "+628123456789", "ABCD-EFGH");
    assert!(pair.contains("=== Account Updated ==="));
    assert!(pair.contains("Pairing code: ABCD-EFGH"));

    let renamed = format_renamed("sales", "support");
    assert!(renamed.contains("Old account ID: sales"));
    assert!(renamed.contains("New account ID: support"));

    let qr = format_qr(
        "main",
        &QrInfo {
            raw_code: "raw".into(),
            deep_link: "https://wa.me/settings/linked_devices".into(),
            ascii_qr: String::new(),
            svg_qr: String::new(),
            html_path: Some("qr.html".into()),
        },
    );
    assert!(qr.contains("QR HTML: qr.html"));
    assert!(qr.contains("Deep link: https://wa.me/settings/linked_devices"));

    let removed = format_simple("remove", "work", "Removed.");
    assert!(removed.contains("Action: remove"));
}

#[test]
fn bridge_requests_match_daemon_routes_and_payloads() {
    assert_eq!(
        super::executor::pair_phone_path("sales team"),
        "/api/accounts/sales%20team/pair-phone"
    );
    assert_eq!(
        super::executor::rename_account_body("support"),
        serde_json::json!({ "new_id": "support" })
    );
}
