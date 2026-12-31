//! Unit tests for `manage_contact`.

use super::args::ManageContactArgs;
use super::output::{format_batch, format_group_members, format_import, format_updated};

#[test]
fn validates_contact_and_segment_action_exclusivity() {
    assert_eq!(
        ManageContactArgs {
            action: "sync".into(),
            ..Default::default()
        }
        .validate()
        .unwrap(),
        "sync"
    );
    assert!(
        ManageContactArgs {
            action: "update".into(),
            contact: Some("+628123".into()),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
    // import requires exactly one of file_path or contacts
    assert!(
        ManageContactArgs {
            action: "import".into(),
            file_path: Some("a.csv".into()),
            contacts: Some(vec!["+628123".into()]),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
    assert!(
        ManageContactArgs {
            action: "import".into(),
            file_path: Some("a.csv".into()),
            ..Default::default()
        }
        .validate()
        .is_ok()
    );
    // create_group rejects group_id
    assert!(
        ManageContactArgs {
            action: "create_group".into(),
            group_id: Some("1".into()),
            group_name: Some("VIP".into()),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
    // add_to_group requires contacts and group identifier
    assert!(
        ManageContactArgs {
            action: "add_to_group".into(),
            group_name: Some("VIP".into()),
            contacts: Some(vec!["+628123".into()]),
            ..Default::default()
        }
        .validate()
        .is_ok()
    );
    assert!(
        ManageContactArgs {
            action: "add_to_group".into(),
            group_name: Some("VIP".into()),
            contacts: Some(vec![]),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
}

#[test]
fn formats_contact_and_partial_group_outputs() {
    let upd = format_updated("6281@s.whatsapp.net", "Maya");
    assert!(upd.contains("Name: Maya"));

    let imp = format_import(120, 3, Some("VIP (1)"));
    assert!(imp.contains("Imported: 120 | Skipped (invalid): 3"));
    assert!(imp.contains("Group: VIP (1)"));

    let del = format_batch("Contacts Deleted", "delete", 1, &["bad".into()]);
    assert!(del.contains("Changed: 1 | Unresolved: 1"));
    assert!(del.contains("Unresolved IDs: bad"));

    let gm = format_group_members("add_to_group", 1, 2, &[]);
    assert!(gm.contains("Action: add_to_group"));
    assert!(gm.contains("Changed: 2 | Unresolved: 0"));
}
