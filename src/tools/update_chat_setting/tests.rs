//! Unit tests for `update_chat_setting`.

use serde_json::json;

use super::args::UpdateChatSettingArgs;
use super::output::{format_read_state, format_setting};

#[test]
fn validates_duration_exclusivity_and_supported_values() {
    assert!(
        UpdateChatSettingArgs {
            chat_id: "6281@s.whatsapp.net".into(),
            action: "unmute".into(),
            duration_seconds: Some(60),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
    assert!(
        UpdateChatSettingArgs {
            chat_id: "6281@s.whatsapp.net".into(),
            action: "mute".into(),
            duration_seconds: Some(0),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
    assert!(
        UpdateChatSettingArgs {
            chat_id: "6281@s.whatsapp.net".into(),
            action: "mute".into(),
            duration_seconds: None,
            ..Default::default()
        }
        .validate()
        .is_ok()
    );
    assert!(
        UpdateChatSettingArgs {
            chat_id: "120363@g.us".into(),
            action: "set_disappearing".into(),
            duration_seconds: Some(123),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
    assert!(
        UpdateChatSettingArgs {
            chat_id: "120363@g.us".into(),
            action: "set_disappearing".into(),
            duration_seconds: Some(86_400),
            ..Default::default()
        }
        .validate()
        .is_ok()
    );
}

#[test]
fn formats_read_mute_and_disappearing_outputs() {
    let read = format_read_state(
        "main",
        "6281@s.whatsapp.net",
        "mark_read",
        &json!({ "unread_count": 0, "marked_unread": false, "receipts_sent": 2 }),
    );
    assert!(read.contains("Unread: 0 | Marked unread: No | Receipts sent: 2"));

    let muted = format_setting("main", "6281@s.whatsapp.net", "mute", Some(3600));
    assert!(muted.contains("Muted: Yes | Duration: 3600 seconds"));

    let off = format_setting("main", "120363@g.us", "set_disappearing", Some(0));
    assert!(off.contains("Disappearing: Off"));
}
