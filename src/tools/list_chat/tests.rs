//! Unit tests for `list_chat`.

use serde_json::json;

use super::args::ListChatArgs;
use super::output::format_chats;
use crate::archive::ChatKind;

#[test]
fn validates_direct_and_group_kinds_and_rejects_bad_values() {
    assert_eq!(ListChatArgs::default().validate().unwrap().kind, None);
    assert_eq!(
        ListChatArgs {
            kind: Some("direct".into()),
            ..Default::default()
        }
        .validate()
        .unwrap()
        .kind,
        Some(ChatKind::Personal)
    );
    assert_eq!(
        ListChatArgs {
            kind: Some("group".into()),
            ..Default::default()
        }
        .validate()
        .unwrap()
        .kind,
        Some(ChatKind::Group)
    );
    let err = ListChatArgs {
        kind: Some("channel".into()),
        ..Default::default()
    }
    .validate()
    .unwrap_err();
    assert!(err.contains("Invalid Arguments"));
    assert!(err.contains("direct"));
}

#[test]
fn formats_empty_and_mixed_chat_lists() {
    let empty = format_chats(&json!({ "chats": [] }), Some("main"));
    assert!(empty.contains("=== Chats (0) ==="));
    assert!(empty.contains("No chats matched."));

    let payload = json!({
        "chats": [
            {
                "account_id": "main",
                "kind": "personal",
                "jid": "628123456789@s.whatsapp.net",
                "name": "Maya",
                "unread_count": 2,
                "marked_unread": true,
                "message_count": 84
            },
            {
                "account_id": "main",
                "kind": "group",
                "jid": "120363000111222@g.us",
                "subject": "Weekend Plans",
                "self_role": "admin",
                "participant_count": 6,
                "unread_count": 0,
                "message_count": 312
            }
        ],
        "refresh_errors": [{ "account_id": "work", "error": "offline" }]
    });
    let out = format_chats(&payload, Some("main"));
    assert!(out.contains("=== Chats (2) ==="));
    assert!(out.contains("Chat ID: 628123456789@s.whatsapp.net | Maya | Direct | Unread: 2 | Marked unread | Msgs: 84"));
    assert!(out.contains("Role: admin | Members: 6 | Unread: 0 | Msgs: 312"));
    assert!(out.contains("Warning: Could not refresh groups for work: offline"));
}
