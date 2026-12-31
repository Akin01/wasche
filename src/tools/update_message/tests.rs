//! Unit tests for `update_message`.

use super::args::UpdateMessageArgs;
use super::output::{format_action, format_edited};

#[test]
fn validates_action_exclusivity_and_pin_durations() {
    let missing_text = UpdateMessageArgs {
        chat_id: "6281@s.whatsapp.net".into(),
        message_id: "M1".into(),
        action: "edit".into(),
        ..Default::default()
    }
    .validate()
    .unwrap_err();
    assert!(missing_text.contains("text"));

    assert!(
        UpdateMessageArgs {
            chat_id: "6281@s.whatsapp.net".into(),
            message_id: "M1".into(),
            action: "react".into(),
            emoji: Some("👍".into()),
            duration_seconds: Some(86_400),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
    assert!(
        UpdateMessageArgs {
            chat_id: "6281@s.whatsapp.net".into(),
            message_id: "M1".into(),
            action: "pin".into(),
            duration_seconds: Some(999),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
    assert!(
        UpdateMessageArgs {
            chat_id: "6281@s.whatsapp.net".into(),
            message_id: "M1".into(),
            action: "pin".into(),
            duration_seconds: Some(604_800),
            ..Default::default()
        }
        .validate()
        .is_ok()
    );
}

#[test]
fn formats_edit_and_reaction_updates() {
    let edit = format_edited("main", "6281@s.whatsapp.net", "M1", "Updated\nbody", Some(1_766_484_000_000));
    assert!(edit.contains("Action: edit"));
    assert!(edit.contains("> Updated\n> body"));

    let react = format_action("main", "6281@s.whatsapp.net", "M1", "react", Some("👍"), None);
    assert!(react.contains("Emoji: 👍"));
}
