//! Raw-text formatter for `open_dashboard`.

use crate::tools::shared::banner;

pub fn format_dashboard(url: &str, launched: bool) -> String {
    let status = if launched {
        "Opened in default browser"
    } else {
        "Browser launch failed; open the URL manually"
    };
    [
        banner("Wasche Dashboard", None),
        format!("URL: {url}"),
        format!("Status: {status}"),
    ]
    .join("\n")
}
