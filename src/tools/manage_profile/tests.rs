//! Unit tests for `manage_profile`.

use super::args::{ManageProfileArgs, ValidatedProfileRequest};
use super::output::{format_profile, format_updated};
use crate::whatsapp::ProfileSummary;

#[test]
fn validates_field_exclusivity_for_all_profile_actions() {
    assert_eq!(
        ManageProfileArgs {
            action: "get".into(),
            ..Default::default()
        }
        .validate()
        .unwrap(),
        ValidatedProfileRequest::Get
    );
    assert!(
        ManageProfileArgs {
            action: "get".into(),
            text: Some("nope".into()),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
    assert!(
        ManageProfileArgs {
            action: "set_name".into(),
            text: Some("   ".into()),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
    assert!(
        ManageProfileArgs {
            action: "set_about".into(),
            text: Some("hi".into()),
            path: Some("a.jpg".into()),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
    assert_eq!(
        ManageProfileArgs {
            action: "set_photo".into(),
            path: Some("avatar.jpg".into()),
            ..Default::default()
        }
        .validate()
        .unwrap(),
        ValidatedProfileRequest::SetPhoto("avatar.jpg")
    );
    assert!(
        ManageProfileArgs {
            action: "remove_photo".into(),
            path: Some("avatar.jpg".into()),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
}

#[test]
fn formats_profile_and_unknown_values_honestly() {
    let summary = ProfileSummary {
        account_id: "main".into(),
        display_name: Some("Maya".into()),
        about: None,
        photo_status: "unknown".into(),
    };
    let text = format_profile(&summary);
    assert!(text.contains("=== Profile ==="));
    assert!(text.contains("Display name: Maya"));
    assert!(text.contains("About: unknown"));
    assert!(text.contains("Photo: unknown"));

    let updated = format_updated(
        "set_about",
        &ProfileSummary {
            about: Some("Back on Monday".into()),
            ..summary
        },
    );
    assert!(updated.contains("Action: set_about"));
    assert!(updated.contains("About: Back on Monday"));
}
