//! Unit tests for `delete_message`.

use serde_json::json;

use super::args::DeleteMessageArgs;
use super::output::format_deleted;
use crate::whatsapp::DeleteScope;

#[test]
fn requires_explicit_valid_scope() {
    assert!(
        DeleteMessageArgs {
            chat_id: "6281@s.whatsapp.net".into(),
            message_id: "M1".into(),
            scope: "all".into(),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
    let (_, _, scope) = DeleteMessageArgs {
        chat_id: "6281@s.whatsapp.net".into(),
        message_id: "M1".into(),
        scope: "everyone".into(),
        ..Default::default()
    }
    .validate()
    .unwrap();
    assert_eq!(scope, DeleteScope::Everyone);
}

#[test]
fn formats_everyone_and_me_deletions() {
    let everyone = format_deleted(
        "main",
        "6281@s.whatsapp.net",
        "M1",
        "everyone",
        &json!({ "message": { "deleted": "sender" } }),
    );
    assert!(everyone.contains("Scope: everyone"));
    assert!(everyone.contains("Deleted as: sender"));

    let me = format_deleted(
        "main",
        "6281@s.whatsapp.net",
        "M1",
        "me",
        &json!({ "removed": 42 }),
    );
    assert!(me.contains("Scope: me"));
    assert!(me.contains("Removed archive row: 42"));
}
