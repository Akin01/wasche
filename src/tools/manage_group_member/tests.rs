//! Unit tests for `manage_group_member`.

use super::args::ManageGroupMemberArgs;
use super::output::format_outcomes;
use crate::whatsapp::GroupMemberOutcome;

#[test]
fn rejects_non_group_chats_and_member_ids_on_leave() {
    assert!(
        ManageGroupMemberArgs {
            chat_id: "6281@s.whatsapp.net".into(),
            action: "add".into(),
            member_ids: Some(vec!["6282@s.whatsapp.net".into()]),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
    assert!(
        ManageGroupMemberArgs {
            chat_id: "120363@g.us".into(),
            action: "leave".into(),
            member_ids: Some(vec!["6282@s.whatsapp.net".into()]),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
    assert!(
        ManageGroupMemberArgs {
            chat_id: "120363@g.us".into(),
            action: "leave".into(),
            ..Default::default()
        }
        .validate()
        .is_ok()
    );
}

#[test]
fn formats_partial_membership_outcomes_and_leave() {
    let outcomes = vec![
        GroupMemberOutcome {
            member_id: "6281@s.whatsapp.net".into(),
            ok: true,
            status: "Added".into(),
        },
        GroupMemberOutcome {
            member_id: "6282@s.whatsapp.net".into(),
            ok: false,
            status: "Invite required".into(),
        },
    ];
    let text = format_outcomes("main", "120363@g.us", "add", &outcomes);
    assert!(text.contains("Member ID: 6281@s.whatsapp.net | Added"));
    assert!(text.contains("Member ID: 6282@s.whatsapp.net | Invite required"));

    let left = format_outcomes("main", "120363@g.us", "leave", &[]);
    assert!(left.contains("Status: Left group"));
}
