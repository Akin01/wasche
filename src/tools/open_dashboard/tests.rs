//! Unit tests for `open_dashboard`.

use super::args::OpenDashboardArgs;
use super::output::format_dashboard;

#[test]
fn rejects_unexpected_fields() {
    assert!(serde_json::from_str::<OpenDashboardArgs>("{}").is_ok());
    assert!(serde_json::from_str::<OpenDashboardArgs>(r#"{"port":3030}"#).is_err());
}

#[test]
fn formats_launched_and_manual_fallback_states() {
    let ok = format_dashboard("http://127.0.0.1:3030", true);
    assert!(ok.contains("=== Wasche Dashboard ==="));
    assert!(ok.contains("URL: http://127.0.0.1:3030"));
    assert!(ok.contains("Opened in default browser"));

    let manual = format_dashboard("http://127.0.0.1:3030", false);
    assert!(manual.contains("open the URL manually"));
}
