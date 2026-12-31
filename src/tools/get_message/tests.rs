//! Unit tests for `get_message`.

use serde_json::json;

use super::args::GetMessageArgs;
use super::output::format_messages;

#[test]
fn validates_paging_conflicts_and_bounds() {
    assert!(
        GetMessageArgs {
            chat_id: "6281@s.whatsapp.net".into(),
            limit: Some(201),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
    assert!(
        GetMessageArgs {
            chat_id: "6281@s.whatsapp.net".into(),
            before_ms: Some(1000),
            around_message_id: Some("M1".into()),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
    assert!(
        GetMessageArgs {
            chat_id: "6281@s.whatsapp.net".into(),
            around_message_id: Some("M1".into()),
            around_ms: Some(2000),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
}

#[test]
fn formats_messages_edits_deletes_anchors_and_next_before_ms() {
    let page = json!({
        "messages": [
            {
                "id": 1,
                "message_id": "M1",
                "sender_name": "Maya",
                "from_me": false,
                "timestamp_ms": 1_766_484_000_000_i64,
                "kind": "text",
                "body": "Line 1\nLine 2"
            },
            {
                "id": 2,
                "message_id": "M2",
                "from_me": true,
                "status": "read",
                "timestamp_ms": 1_766_484_120_000_i64,
                "kind": "text",
                "edited_ms": 1_766_484_150_000_i64,
                "body": "Updated text"
            },
            {
                "id": 3,
                "message_id": "M3",
                "from_me": false,
                "sender_name": "Alex",
                "timestamp_ms": 1_766_484_200_000_i64,
                "kind": "text",
                "deleted": "sender"
            }
        ],
        "anchor_id": 2,
        "has_more_before": true,
        "history_sync": { "status": "more_available", "received": 50 }
    });
    let text = format_messages("6281@s.whatsapp.net", &page);
    assert!(text.contains("=== Messages (3) ==="));
    assert!(text.contains("History sync: more_available (received: 50)"));
    assert!(text.contains("> Line 1\n> Line 2"));
    assert!(text.contains("You (read) | Message ID: M2 | Edited | Anchor"));
    assert!(text.contains("> [Deleted by sender]"));
    assert!(text.contains("Next before_ms: 1766484000000"));

    let empty = format_messages("6281@s.whatsapp.net", &json!({ "messages": [] }));
    assert!(empty.contains("No stored messages found"));
    assert!(!empty.contains("Next before_ms:"));
}
