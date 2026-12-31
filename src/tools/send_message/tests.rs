//! Unit tests for `send_message`.

use super::args::SendMessageArgs;
use super::output::format_accepted;

#[test]
fn validates_text_attachment_and_combined_rules() {
    // Neither text nor attachment_path -> error
    assert!(
        SendMessageArgs {
            chat_id: "+628123456789".into(),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
    // Text-only rejects send_as / file_name
    assert!(
        SendMessageArgs {
            chat_id: "+628123456789".into(),
            text: Some("hi".into()),
            send_as: Some("media".into()),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
    // file_name disallowed on media mode
    assert!(
        SendMessageArgs {
            chat_id: "+628123456789".into(),
            attachment_path: Some("photo.jpg".into()),
            send_as: Some("media".into()),
            file_name: Some("renamed.jpg".into()),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
    // Both text + attachment + quote allowed together
    let args = SendMessageArgs {
        chat_id: "+628123456789".into(),
        text: Some("See invoice".into()),
        attachment_path: Some("invoice.pdf".into()),
        send_as: Some("document".into()),
        file_name: Some("INV-1.pdf".into()),
        reply_to_message_id: Some("M1".into()),
        account_id: None,
    };
    let req = args.validate().unwrap();
    assert_eq!(req.text, Some("See invoice"));
    assert_eq!(req.reply_to_message_id, Some("M1"));
}

#[test]
fn formats_plain_reply_and_attachment_acceptances() {
    let reply = format_accepted("main", "6281@s.whatsapp.net", "M2", Some("M1"), None, None);
    assert!(reply.contains("=== Message Accepted ==="));
    assert!(reply.contains("Reply to: M1"));

    let att = format_accepted(
        "main",
        "6281@s.whatsapp.net",
        "M3",
        None,
        Some(("invoice.pdf", "document")),
        Some("Please review."),
    );
    assert!(att.contains("Attachment: invoice.pdf (document)"));
    assert!(att.contains("Caption: Please review."));
}
