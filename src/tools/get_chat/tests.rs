//! Unit tests for `get_chat`.

use serde_json::json;

use super::args::GetChatArgs;
use super::error::members_on_direct_chat;
use super::output::format_chat_detail;

#[test]
fn validates_chat_id_and_rejects_members_on_direct_chat_error() {
    assert!(GetChatArgs { chat_id: "   ".into(), ..Default::default() }.validate().is_err());
    let args = GetChatArgs {
        chat_id: " 120363@g.us ".into(),
        include_members: Some(true),
        refresh: Some(true),
        account_id: None,
    };
    let (id, inc, ref_) = args.validate().unwrap();
    assert_eq!((id, inc, ref_), ("120363@g.us", true, true));

    let err = members_on_direct_chat("628123@s.whatsapp.net");
    assert!(err.contains("Invalid Arguments"));
    assert!(err.contains("include_members"));
}

#[test]
fn formats_group_with_members_and_direct_chat() {
    let group = json!({
        "kind": "group",
        "subject": "Weekend Plans",
        "description": "Trip notes",
        "creator": "6281@s.whatsapp.net",
        "self_role": "admin",
        "can_send": true,
        "is_announcement": false,
        "is_locked": false,
        "ephemeral_secs": 86400,
        "members": [
            { "jid": "6281@s.whatsapp.net", "name": "Maya", "role": "admin" },
            { "jid": "6282@s.whatsapp.net", "name": "Alex", "role": "member" }
        ]
    });
    let g_out = format_chat_detail("main", "120363@g.us", &group, true);
    assert!(g_out.contains("=== Group Chat ==="));
    assert!(g_out.contains("Disappearing: 86400s"));
    assert!(g_out.contains("Members (2):"));
    assert!(g_out.contains("Member ID: 6281@s.whatsapp.net | Maya | admin"));

    let direct = json!({
        "name": "Maya",
        "phone_number": "+628123456789",
        "unread_count": 2,
        "message_count": 84
    });
    let d_out = format_chat_detail("main", "628123456789@s.whatsapp.net", &direct, false);
    assert!(d_out.contains("=== Direct Chat ==="));
    assert!(d_out.contains("Name: Maya"));
    assert!(d_out.contains("Unread: 2 | Stored messages: 84"));

    // Derive sendability from `connected` and `send_block_reason` (real GroupChatDetail payload).
    let offline_group = json!({
        "kind": "group",
        "subject": "Team",
        "self_role": "member",
        "connected": false,
        "send_block_reason": "offline"
    });
    let off_out = format_chat_detail("main", "120363@g.us", &offline_group, false);
    assert!(off_out.contains("Can send: No (offline)"));

    let announce_group = json!({
        "kind": "group",
        "subject": "News",
        "self_role": "member",
        "connected": true,
        "is_announcement": true,
        "send_block_reason": "announcement_only"
    });
    let ann_out = format_chat_detail("main", "120363@g.us", &announce_group, false);
    assert!(ann_out.contains("Can send: No (announcement_only)"));
}
