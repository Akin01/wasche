//! Execution logic for `send_message` (preserves `normalize_phone_number` for new numbers).

use base64::Engine as _;

use crate::pacing::normalize_phone_number;
use crate::tools::shared::{
    MAX_DOCUMENT_BYTES, MAX_INLINE_MEDIA_BYTES, configured_upload_roots, detect_mime_type,
    invalid_field, validate_upload_path,
};
use crate::tools::{ToolContext, ToolOutput};

use super::args::SendMessageArgs;
use super::{error, output};

pub async fn execute(ctx: &ToolContext, args: SendMessageArgs) -> ToolOutput {
    let req = match args.validate() {
        Ok(r) => r,
        Err(msg) => return ToolOutput::err(msg),
    };
    let account_id = match ctx.resolve_account(args.account_id.as_deref()).await {
        Ok(id) => id,
        Err(e) => return ToolOutput::err(error::from_raw(req.chat_id, &e)),
    };

    // Preserve new-number messaging: only call `normalize_phone_number` when no `@` JID domain
    // is given, so sending to a phone number that has no existing chat row still works.
    let target_jid = if req.chat_id.contains('@') {
        req.chat_id.to_string()
    } else if let Some((_, jid)) = normalize_phone_number(req.chat_id) {
        jid
    } else {
        return ToolOutput::err(invalid_field(
            "send_message",
            format!("'{}' is not a valid chat JID or international phone number.", req.chat_id),
            None,
            Some("Provide a JID (…@s.whatsapp.net / …@g.us) or phone number like +628123456789."),
        ));
    };

    if let Some(raw_path) = req.attachment_path {
        let roots = configured_upload_roots();
        let path = match validate_upload_path("send_message", "attachment_path", raw_path, roots.as_deref()) {
            Ok(p) => p,
            Err(msg) => return ToolOutput::err(msg),
        };
        let mime = detect_mime_type(&path);
        let as_document = req.send_as == Some("document")
            || (!mime.starts_with("image/") && !mime.starts_with("video/"));
        let max_bytes = if as_document {
            MAX_DOCUMENT_BYTES
        } else {
            MAX_INLINE_MEDIA_BYTES
        };
        let data = match std::fs::read(&path) {
            Ok(b) if b.is_empty() => {
                return ToolOutput::err(invalid_field(
                    "send_message",
                    "Attachment file is empty.",
                    Some(raw_path),
                    None,
                ));
            }
            Ok(b) if b.len() as u64 > max_bytes => {
                return ToolOutput::err(invalid_field(
                    "send_message",
                    format!(
                        "File exceeds the {} MB limit for {} mode.",
                        max_bytes / (1024 * 1024),
                        if as_document { "document" } else { "media" }
                    ),
                    Some(raw_path),
                    Some("Choose a smaller file or use send_as: \"document\" (up to 100 MB)."),
                ));
            }
            Ok(b) => b,
            Err(e) => {
                return ToolOutput::err(error::from_raw(&target_jid, &format!("Could not read attachment: {e}")));
            }
        };
        let display_name = req
            .file_name
            .map(ToString::to_string)
            .or_else(|| path.file_name().map(|n| n.to_string_lossy().to_string()))
            .unwrap_or_else(|| "attachment".to_string());
        let mode_label = if as_document { "document" } else { "media" };

        let msg_id = if ctx.is_bridge() {
            let body = serde_json::json!({
                "recipient": target_jid,
                "message": req.text.unwrap_or(""),
                "account_id": account_id,
                "reply_to_message_id": req.reply_to_message_id,
                "attachment": {
                    "file_name": display_name,
                    "file_data": base64::prelude::BASE64_STANDARD.encode(&data),
                    "mime_type": mime,
                    "send_as": mode_label,
                }
            });
            match ctx.bridge_post_json("/api/messages/send", &body) {
                Ok(raw) => serde_json::from_str::<serde_json::Value>(&raw)
                    .ok()
                    .and_then(|v| v["message_id"].as_str().map(ToString::to_string))
                    .unwrap_or_else(|| "unknown".to_string()),
                Err(e) => return ToolOutput::err(error::from_raw(&target_jid, &e)),
            }
        } else {
            let engine = match ctx.account_manager().get_account(Some(&account_id)).await {
                Ok(e) => e,
                Err(e) => return ToolOutput::err(error::from_anyhow(&target_jid, &e)),
            };
            match engine
                .send_media_with_reply(
                    &target_jid,
                    data,
                    &display_name,
                    mime,
                    req.text,
                    None,
                    as_document,
                    req.reply_to_message_id,
                )
                .await
            {
                Ok(id) => id,
                Err(e) => return ToolOutput::err(error::from_anyhow(&target_jid, &e)),
            }
        };

        return ToolOutput::ok(output::format_accepted(
            &account_id,
            &target_jid,
            &msg_id,
            req.reply_to_message_id,
            Some((&display_name, mode_label)),
            req.text,
        ));
    }

    let text = req.text.unwrap();
    let msg_id = if ctx.is_bridge() {
        let body = serde_json::json!({
            "recipient": target_jid,
            "message": text,
            "account_id": account_id,
            "reply_to_message_id": req.reply_to_message_id,
        });
        match ctx.bridge_post_json("/api/messages/send", &body) {
            Ok(raw) => serde_json::from_str::<serde_json::Value>(&raw)
                .ok()
                .and_then(|v| v["message_id"].as_str().map(ToString::to_string))
                .unwrap_or_else(|| "unknown".to_string()),
            Err(e) => return ToolOutput::err(error::from_raw(&target_jid, &e)),
        }
    } else {
        let engine = match ctx.account_manager().get_account(Some(&account_id)).await {
            Ok(e) => e,
            Err(e) => return ToolOutput::err(error::from_anyhow(&target_jid, &e)),
        };
        match engine
            .send_text_with_reply(&target_jid, text, req.reply_to_message_id)
            .await
        {
            Ok(id) => id,
            Err(e) => return ToolOutput::err(error::from_anyhow(&target_jid, &e)),
        }
    };

    ToolOutput::ok(output::format_accepted(
        &account_id,
        &target_jid,
        &msg_id,
        req.reply_to_message_id,
        None,
        None,
    ))
}
