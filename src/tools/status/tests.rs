//! Unit tests for `status`.

use std::collections::BTreeMap;

use super::args::StatusArgs;
use super::output::format_status;
use crate::account::AccountSummary;
use crate::archive::{HistorySyncRun, HistorySyncRunState};
use crate::whatsapp::ConnectionStatus;

fn sample_account(id: &str, active: bool, status: ConnectionStatus) -> AccountSummary {
    AccountSummary {
        account_id: id.into(),
        status,
        phone_number: Some("+628123456789".into()),
        push_name: Some("Maya".into()),
        is_active: active,
        link_history_days: 365,
        history_sync: Some(HistorySyncRun {
            started_ms: 1000,
            last_ms: 2000,
            parts: 4,
            messages: 1240,
            progress: Some(100),
            state: HistorySyncRunState::Done,
        }),
    }
}

#[test]
fn validates_optional_account_id_and_rejects_unknown_fields() {
    assert_eq!(StatusArgs { account_id: None }.validate().unwrap(), None);
    assert_eq!(
        StatusArgs {
            account_id: Some("  main  ".into())
        }
        .validate()
        .unwrap(),
        Some("main")
    );
    let err = StatusArgs {
        account_id: Some("   ".into()),
    }
    .validate()
    .unwrap_err();
    assert!(err.contains("Invalid Arguments"));

    let extra: Result<StatusArgs, _> = serde_json::from_str(r#"{"bogus":true}"#);
    assert!(extra.is_err());
}

#[test]
fn formats_empty_account_list_with_setup_hint() {
    let text = format_status(&[], &BTreeMap::new());
    assert!(text.contains("=== Wasche Status (0) ==="));
    assert!(text.contains("manage_account"));
    assert!(text.contains("open_dashboard"));
}

#[test]
fn formats_connected_and_failed_accounts_with_sync_and_contacts() {
    let accounts = vec![
        sample_account(
            "main",
            true,
            ConnectionStatus::Connected {
                phone_number: Some("+628123456789".into()),
                push_name: Some("Maya".into()),
            },
        ),
        AccountSummary {
            account_id: "work".into(),
            status: ConnectionStatus::Failed {
                error: "session expired".into(),
            },
            phone_number: None,
            push_name: None,
            is_active: false,
            link_history_days: 90,
            history_sync: None,
        },
    ];
    let counts = BTreeMap::from([("main".to_string(), 182usize)]);
    let text = format_status(&accounts, &counts);
    assert!(text.contains("=== Wasche Status (2) ==="));
    assert!(text.contains("Account ID: main | Active: Yes | Connection: Connected"));
    assert!(text.contains("History sync: done (parts: 4, messages: 1240, progress: 100%, window: 365 days)"));
    assert!(text.contains("Contacts archived: 182"));
    assert!(text.contains("Account ID: work | Active: No | Connection: Failed"));
    assert!(text.contains("History sync: idle (window: 90 days)"));
    assert!(text.contains("Error: session expired"));
}
