//! Unit tests for `list_contact`.

use serde_json::json;

use super::args::{ListContactArgs, ValidatedListContact};
use super::output::{format_contacts, format_groups};

#[test]
fn validates_contacts_and_groups_views() {
    assert!(matches!(
        ListContactArgs::default().validate().unwrap(),
        ValidatedListContact::Contacts {
            limit: 50,
            offset: 0,
            ..
        }
    ));
    assert_eq!(
        ListContactArgs {
            view: Some("groups".into()),
            ..Default::default()
        }
        .validate()
        .unwrap(),
        ValidatedListContact::Groups
    );
    // Rejects contact filters when view is groups
    assert!(
        ListContactArgs {
            view: Some("groups".into()),
            query: Some("Maya".into()),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
    // Rejects combining group_id and group_name
    assert!(
        ListContactArgs {
            group_id: Some("1".into()),
            group_name: Some("VIP".into()),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
}

#[test]
fn formats_contacts_paging_hint_and_groups_list() {
    let payload = json!({
        "contacts": [
            {
                "id": "6281@s.whatsapp.net",
                "full_name": "Maya",
                "phone_number": "+6281",
                "groups": [{ "name": "Friends" }]
            }
        ]
    });
    let paged = format_contacts(&payload, 3, 0);
    assert!(paged.contains("=== Contacts (1 of 3) ==="));
    assert!(paged.contains("Groups: Friends"));
    assert!(paged.contains("Next offset: 1"));

    let last = format_contacts(&payload, 1, 0);
    assert!(!last.contains("Next offset:"));

    let groups = format_groups(&json!({
        "groups": [{ "id": 1, "name": "VIP", "member_count": 42, "color": "#53bdeb" }]
    }));
    assert!(groups.contains("=== Contact Groups (1) ==="));
    assert!(groups.contains("Group ID: 1 | VIP | Members: 42 | Color: #53bdeb"));
}
