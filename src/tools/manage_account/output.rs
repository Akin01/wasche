//! Raw-text formatter for `manage_account`.

use crate::tools::shared::banner;
use crate::whatsapp::QrInfo;

pub fn format_simple(action: &str, account_id: &str, detail: &str) -> String {
    [
        banner("Account Updated", None),
        format!("Action: {action}"),
        format!("Account ID: {account_id}"),
        format!("Detail: {detail}"),
    ]
    .join("\n")
}

pub fn format_renamed(old_id: &str, new_id: &str) -> String {
    [
        banner("Account Updated", None),
        "Action: rename".to_string(),
        format!("Old account ID: {old_id}"),
        format!("New account ID: {new_id}"),
    ]
    .join("\n")
}

pub fn format_pair_code(account_id: &str, phone: &str, code: &str) -> String {
    [
        banner("Account Updated", None),
        "Action: pair_code".to_string(),
        format!("Account ID: {account_id}"),
        format!("Phone: {phone}"),
        format!("Pairing code: {code}"),
    ]
    .join("\n")
}

pub fn format_qr(account_id: &str, qr: &QrInfo) -> String {
    let mut lines = vec![
        banner("Account QR Code", None),
        format!("Account ID: {account_id}"),
    ];
    if let Some(html) = qr.html_path.as_deref().filter(|s| !s.is_empty()) {
        lines.push(format!("QR HTML: {html}"));
    }
    lines.push(format!("Deep link: {}", qr.deep_link));
    lines.push(format!("Raw QR: {}", qr.raw_code));
    lines.join("\n")
}
