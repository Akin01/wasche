//! Error mapping for `open_dashboard`.

use crate::tools::shared::format_error;

pub fn open_failed(url: &str, detail: &str) -> String {
    format_error(
        "Operation Failed",
        "open_dashboard",
        format!("Could not launch the default browser: {detail}"),
        Some(&format!("URL: {url}")),
        Some("Open the URL manually in your browser."),
    )
}
