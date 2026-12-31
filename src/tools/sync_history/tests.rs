//! Unit tests for `sync_history`.

use serde_json::json;

use super::args::{SyncHistoryArgs, ValidatedSyncHistory};
use super::output::{format_chat_sync, format_full_sync};

#[test]
fn validates_chat_and_full_scopes_and_rejects_cross_fields() {
    assert_eq!(
        SyncHistoryArgs {
            scope: "chat".into(),
            chat_id: Some("6281@s.whatsapp.net".into()),
            ..Default::default()
        }
        .validate()
        .unwrap(),
        ValidatedSyncHistory::Chat {
            chat_id: "6281@s.whatsapp.net",
            count: 50,
        }
    );
    assert!(
        SyncHistoryArgs {
            scope: "chat".into(),
            chat_id: Some("6281@s.whatsapp.net".into()),
            days: Some(30),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
    assert!(
        SyncHistoryArgs {
            scope: "full".into(),
            chat_id: Some("6281@s.whatsapp.net".into()),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
    assert!(
        SyncHistoryArgs {
            scope: "full".into(),
            days: Some(0),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
}

#[test]
fn formats_chat_and_full_sync_responses() {
    let chat = format_chat_sync("main", "6281@s.whatsapp.net", 50);
    assert!(chat.contains("=== History Sync Requested ==="));
    assert!(chat.contains("Check get_message"));

    let full = format_full_sync(
        "main",
        &json!({
            "state": "answered",
            "response": "not_business",
            "messages_received": 0,
            "message": "Only WhatsApp Business shares full history."
        }),
    );
    assert!(full.contains("Response: not_business"));
    assert!(full.contains("Only WhatsApp Business"));
}
