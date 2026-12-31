//! Shared helpers for all 19 Wasche MCP tools.
//!
//! Keeping these helpers in one module ensures every tool speaks the exact same language:
//! - Flat JSON schemas validate action-dependent fields in Rust instead of JSON `oneOf`/`default`.
//! - Every error uses the 3-part recovery format (`What failed`, `Context`, `How to fix`) so small
//!   models can self-correct without seeing raw parser traces or provider debug dumps.
//! - Raw-text outputs use consistent `=== Banner ===` headers, quoted `>` message bodies, and
//!   explicit pagination hints (`Next offset:` / `Next before_ms:`) only when more rows exist.

use std::path::{Path, PathBuf};

use crate::whatsapp::ChatError;

/// Maximum safe upload size for inline media (16 MiB) and raw documents (100 MiB).
pub const MAX_INLINE_MEDIA_BYTES: u64 = 16 * 1024 * 1024;
pub const MAX_DOCUMENT_BYTES: u64 = 100 * 1024 * 1024;

/// Formats a consistent 3-part recovery error message shown to the LLM with `isError: true`.
///
/// The three labeled lines give small models everything needed to recover in one retry:
/// 1. `What failed:` explains which field or operation broke.
/// 2. `Context:` echoes the relevant IDs so the model knows what it targeted.
/// 3. `How to fix:` provides a concrete next step or minimal copyable input.
pub fn format_error(
    kind: &str,
    tool: &str,
    what_failed: impl AsRef<str>,
    context: Option<&str>,
    how_to_fix: Option<&str>,
) -> String {
    let mut lines = vec![
        format!("=== ERROR: {kind} ({tool}) ==="),
        format!("What failed: {}", what_failed.as_ref().trim()),
    ];
    if let Some(ctx) = context.map(str::trim).filter(|s| !s.is_empty()) {
        lines.push(format!("Context: {ctx}"));
    }
    if let Some(fix) = how_to_fix.map(str::trim).filter(|s| !s.is_empty()) {
        lines.push(format!("How to fix: {fix}"));
    }
    lines.join("\n")
}

/// Convenience helper for `Invalid Arguments` errors naming one field.
pub fn invalid_field(
    tool: &str,
    what_failed: impl AsRef<str>,
    context: Option<&str>,
    how_to_fix: Option<&str>,
) -> String {
    format_error("Invalid Arguments", tool, what_failed, context, how_to_fix)
}

/// Rejects an optional field that does not apply to the chosen `action` or `view`.
///
/// Because flat schemas do not use `oneOf`, Rust explicitly checks exclusivity so a model that
/// accidentally passes e.g. `emoji` to `action: "edit"` gets a clear correction message.
pub fn reject_unexpected<T>(
    tool: &str,
    mode_label: &str,
    mode_value: &str,
    field: &str,
    value: &Option<T>,
) -> Result<(), String> {
    if value.is_some() {
        return Err(invalid_field(
            tool,
            format!("Field '{field}' is not allowed when {mode_label} is '{mode_value}'."),
            None,
            Some(&format!(
                "Omit '{field}' when calling {tool} with {mode_label}: \"{mode_value}\"."
            )),
        ));
    }
    Ok(())
}

/// Trims a required string field and rejects missing or whitespace-only values.
pub fn require_nonblank<'a>(
    tool: &str,
    field: &str,
    value: Option<&'a str>,
    how_to_fix: &str,
) -> Result<&'a str, String> {
    match value.map(str::trim).filter(|s| !s.is_empty()) {
        Some(trimmed) => Ok(trimmed),
        None => Err(invalid_field(
            tool,
            format!("Field '{field}' is required and cannot be blank."),
            None,
            Some(how_to_fix),
        )),
    }
}

/// Returns an `Outcome Unknown` error when an outbound request may already have reached WhatsApp.
pub fn outcome_unknown(tool: &str, context: &str, next_check: &str) -> String {
    format_error(
        "Outcome Unknown",
        tool,
        "The request timed out or lost confirmation before acceptance was confirmed.",
        Some(context),
        Some(next_check),
    )
}

/// Maps any `anyhow::Error` (preferring typed [`ChatError`] variants) into the 3-part format.
pub fn map_anyhow_error(tool: &str, context: Option<&str>, err: &anyhow::Error) -> String {
    if let Some(chat_err) = err.downcast_ref::<ChatError>() {
        return map_chat_error(tool, context, chat_err);
    }
    let msg = err.to_string();
    if is_timeout_message(&msg) {
        return outcome_unknown(
            tool,
            context.unwrap_or("Outbound WhatsApp request."),
            "Check get_message to confirm whether the message arrived before retrying.",
        );
    }
    map_string_error(tool, context, &msg)
}

/// Maps a typed [`ChatError`] into an actionable 3-part recovery error.
pub fn map_chat_error(tool: &str, context: Option<&str>, err: &ChatError) -> String {
    match err {
        ChatError::Offline => format_error(
            "Account Offline",
            tool,
            err.to_string(),
            context,
            Some("Check status to confirm the account is connected before retrying."),
        ),
        ChatError::NoAnchor => format_error(
            "No History Anchor",
            tool,
            err.to_string(),
            context,
            Some("Wait for a new message in this chat or use sync_history with scope: \"full\" (WhatsApp Business only)."),
        ),
        ChatError::SendBlocked(_) => format_error(
            "Not Allowed",
            tool,
            err.to_string(),
            context,
            Some("Verify your membership and role in this group with get_chat."),
        ),
        ChatError::NotFound(_) => format_error(
            "Not Found",
            tool,
            err.to_string(),
            context,
            Some("Verify the exact ID using list_chat, list_contact, or get_message."),
        ),
        ChatError::NotAllowed(_) => format_error(
            "Not Allowed",
            tool,
            err.to_string(),
            context,
            None,
        ),
        ChatError::TooOld(_) => format_error(
            "Window Expired",
            tool,
            err.to_string(),
            context,
            Some("Send a follow-up message instead, or use delete_message with scope: \"me\" when appropriate."),
        ),
        ChatError::Invalid(_) => invalid_field(tool, err.to_string(), context, None),
        ChatError::NotSupported(_) => format_error(
            "Not Supported",
            tool,
            err.to_string(),
            context,
            None,
        ),
        ChatError::FetchFailed(_) => format_error(
            "Provider Error",
            tool,
            err.to_string(),
            context,
            Some("Check status and retry once the account is connected."),
        ),
    }
}

/// Maps a bridge-mode HTTP error string into the 3-part recovery format.
pub fn map_string_error(tool: &str, context: Option<&str>, raw: &str) -> String {
    let lower = raw.to_lowercase();
    let kind = if lower.contains("not connected") || lower.contains("offline") {
        "Account Offline"
    } else if lower.contains("not found") {
        "Not Found"
    } else if is_timeout_message(raw) {
        return outcome_unknown(
            tool,
            context.unwrap_or("Outbound WhatsApp request."),
            "Check get_message to verify whether the action succeeded before retrying.",
        );
    } else if lower.contains("invalid") || lower.contains("required") || lower.contains("must be") {
        "Invalid Arguments"
    } else if lower.contains("not allowed") || lower.contains("only admins") || lower.contains("only edit") {
        "Not Allowed"
    } else if lower.contains("too old") || lower.contains("expired") || lower.contains("15 minutes") || lower.contains("2 days") {
        "Window Expired"
    } else if lower.contains("not supported") {
        "Not Supported"
    } else {
        "Operation Failed"
    };
    format_error(kind, tool, raw, context, None)
}

fn is_timeout_message(msg: &str) -> bool {
    let lower = msg.to_lowercase();
    lower.contains("timed out") || lower.contains("timeout") || lower.contains("connection reset")
}

/// Validates a page size limit against Wasche's real bounds (`1..=max`, or default when omitted).
pub fn resolve_limit(
    tool: &str,
    limit: Option<usize>,
    default: usize,
    max: Option<usize>,
) -> Result<usize, String> {
    match limit {
        None => Ok(default),
        Some(0) => Err(invalid_field(
            tool,
            "limit must be at least 1.",
            None,
            Some(&match max {
                Some(m) => format!("Pass limit between 1 and {m}, or omit it to use {default}."),
                None => format!("Pass limit >= 1, or omit it to use {default}."),
            }),
        )),
        Some(n) if max.is_some_and(|m| n > m) => {
            let m = max.unwrap();
            Err(invalid_field(
                tool,
                format!("limit ({n}) exceeds the maximum of {m}."),
                None,
                Some(&format!("Pass limit between 1 and {m}.")),
            ))
        }
        Some(n) => Ok(n),
    }
}

/// Formats a standard banner header, optionally including an item count in parentheses.
pub fn banner(title: &str, count: Option<usize>) -> String {
    match count {
        Some(n) => format!("=== {title} ({n}) ==="),
        None => format!("=== {title} ==="),
    }
}

/// Formats a multi-line WhatsApp message body with `> ` on every line so quoted content stands
/// apart cleanly from tool metadata lines.
pub fn quote_body(text: &str) -> String {
    text.lines()
        .map(|line| format!("> {line}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Formats a Unix millisecond timestamp as compact UTC (`YYYY-MM-DD HH:MM UTC`) without pulling
/// in an extra date crate.
pub fn format_timestamp_ms(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let day_secs = secs.rem_euclid(86_400);
    let hour = day_secs / 3_600;
    let minute = (day_secs % 3_600) / 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02} UTC")
}

/// Howard Hinnant's civil-from-days algorithm converting Unix epoch days to `(year, month, day)`.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m as u32, d as u32)
}

/// Infers a MIME type from a file extension for outgoing attachments.
pub fn detect_mime_type(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "wav" => "audio/wav",
        "pdf" => "application/pdf",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "txt" => "text/plain",
        "csv" => "text/csv",
        _ => "application/octet-stream",
    }
}

/// Reads optional `WASCHE_UPLOAD_ROOTS` (PATH-separator-delimited) directory allowlist.
///
/// When unset or blank, returns `None` so existing Wasche local-path behavior stays unchanged.
pub fn configured_upload_roots() -> Option<Vec<PathBuf>> {
    let raw = std::env::var("WASCHE_UPLOAD_ROOTS").ok()?;
    let sep = if cfg!(windows) { ';' } else { ':' };
    let roots: Vec<PathBuf> = raw
        .split(sep)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .collect();
    (!roots.is_empty()).then_some(roots)
}

/// Validates a local upload path before reading its bytes.
///
/// Always rejects empty strings, Windows device prefixes (`\\.\`, `\\?\`), missing files, and
/// non-regular files (directories/FIFOs/devices). When `allowed_roots` is `Some(...)`, canonicalizes
/// both the target and every root so symlinks or junctions cannot escape an allowed directory.
pub fn validate_upload_path(
    tool: &str,
    field: &str,
    raw_path: &str,
    allowed_roots: Option<&[PathBuf]>,
) -> Result<PathBuf, String> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Err(invalid_field(
            tool,
            format!("Field '{field}' cannot be empty."),
            None,
            Some("Provide a valid path to a local regular file."),
        ));
    }
    if trimmed.starts_with(r"\\.\") || trimmed.starts_with(r"\\?\") {
        return Err(invalid_field(
            tool,
            format!("Field '{field}' cannot reference a Windows device path."),
            Some(trimmed),
            Some("Provide a normal file path inside an allowed folder."),
        ));
    }
    let path = Path::new(trimmed);
    let canonical = std::fs::canonicalize(path).map_err(|_| {
        invalid_field(
            tool,
            format!("File does not exist or cannot be accessed: {trimmed}"),
            None,
            Some(&format!("Check '{field}' and ensure the file is readable.")),
        )
    })?;
    let meta = std::fs::metadata(&canonical).map_err(|_| {
        invalid_field(
            tool,
            format!("Cannot read metadata for file: {trimmed}"),
            None,
            None,
        )
    })?;
    if !meta.is_file() {
        return Err(invalid_field(
            tool,
            format!("Field '{field}' must point to a regular file, not a directory or special file."),
            Some(trimmed),
            None,
        ));
    }
    if let Some(roots) = allowed_roots {
        let inside = roots.iter().any(|root| {
            std::fs::canonicalize(root)
                .ok()
                .is_some_and(|canon_root| canonical.starts_with(&canon_root))
        });
        if !inside {
            return Err(invalid_field(
                tool,
                format!("Path '{trimmed}' is outside WASCHE_UPLOAD_ROOTS."),
                None,
                Some("Move the file inside one of the configured WASCHE_UPLOAD_ROOTS directories."),
            ));
        }
    }
    Ok(canonical)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn format_error_renders_three_parts_cleanly() {
        let out = format_error(
            "Invalid Arguments",
            "update_message",
            "The edit action requires text.",
            Some("Chat ID 6281@s.whatsapp.net, message ID M1."),
            Some("Pass text with the replacement body."),
        );
        assert!(out.starts_with("=== ERROR: Invalid Arguments (update_message) ===\n"));
        assert!(out.contains("What failed: The edit action requires text."));
        assert!(out.contains("Context: Chat ID 6281@s.whatsapp.net, message ID M1."));
        assert!(out.contains("How to fix: Pass text with the replacement body."));
    }

    #[test]
    fn reject_unexpected_names_action_and_field() {
        let err = reject_unexpected("update_message", "action", "edit", "emoji", &Some("👍"))
            .unwrap_err();
        assert!(err.contains("emoji"));
        assert!(err.contains("edit"));
        assert!(reject_unexpected::<String>("update_message", "action", "edit", "emoji", &None).is_ok());
    }

    #[test]
    fn resolve_limit_enforces_defaults_and_bounds() {
        assert_eq!(resolve_limit("get_message", None, 50, Some(200)).unwrap(), 50);
        assert_eq!(resolve_limit("get_message", Some(200), 50, Some(200)).unwrap(), 200);
        assert!(resolve_limit("get_message", Some(0), 50, Some(200)).is_err());
        assert!(resolve_limit("get_message", Some(201), 50, Some(200)).is_err());
        assert_eq!(resolve_limit("list_contact", Some(500), 50, None).unwrap(), 500);
    }

    #[test]
    fn quote_body_and_timestamps_format_predictably() {
        assert_eq!(quote_body("line 1\nline 2"), "> line 1\n> line 2");
        assert_eq!(format_timestamp_ms(0), "1970-01-01 00:00 UTC");
        assert_eq!(format_timestamp_ms(1_766_484_000_000), "2025-12-23 10:00 UTC");
    }

    #[test]
    fn validate_upload_path_rejects_bad_paths_and_outside_roots() {
        let allowed = tempdir().unwrap();
        let outside = tempdir().unwrap();
        let good_file = allowed.path().join("invoice.pdf");
        let bad_file = outside.path().join("secret.txt");
        std::fs::write(&good_file, b"pdf").unwrap();
        std::fs::write(&bad_file, b"secret").unwrap();

        assert!(validate_upload_path("send_message", "attachment_path", "", None).is_err());
        assert!(
            validate_upload_path("send_message", "attachment_path", r"\\.\COM1", None).is_err()
        );
        assert!(
            validate_upload_path(
                "send_message",
                "attachment_path",
                allowed.path().to_str().unwrap(),
                None
            )
            .is_err()
        );
        assert!(
            validate_upload_path(
                "send_message",
                "attachment_path",
                good_file.to_str().unwrap(),
                Some(&[allowed.path().to_path_buf()])
            )
            .is_ok()
        );
        assert!(
            validate_upload_path(
                "send_message",
                "attachment_path",
                bad_file.to_str().unwrap(),
                Some(&[allowed.path().to_path_buf()])
            )
            .is_err()
        );
    }

    #[test]
    fn maps_timeout_to_outcome_unknown() {
        let err = map_string_error("send_message", Some("Chat 6281@s.whatsapp.net"), "request timed out");
        assert!(err.contains("Outcome Unknown"));
        assert!(err.contains("get_message"));
    }

    #[test]
    fn detects_common_mime_types() {
        assert_eq!(detect_mime_type(Path::new("photo.JPG")), "image/jpeg");
        assert_eq!(detect_mime_type(Path::new("invoice.pdf")), "application/pdf");
        assert_eq!(detect_mime_type(Path::new("data.bin")), "application/octet-stream");
    }
}
