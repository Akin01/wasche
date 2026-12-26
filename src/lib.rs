pub mod account;
pub mod archive;
pub mod import;
pub mod mcp;
pub mod pacing;
pub mod sidecar;
pub mod tools;
pub mod web;
pub mod whatsapp;

pub use account::{AccountManager, AccountSummary};
pub use archive::{
    Archive, BroadcastCampaign, BroadcastRecipient, Contact, ContactGroup, GroupTag, NewRecipient,
};
pub use mcp::WascheMcpServer;
pub use pacing::{
    TemplateSender, calculate_jitter_delay_secs, calculate_typing_duration_ms,
    interpolate_template, normalize_phone_number, normalize_phone_number_with_default,
};
pub use sidecar::{SidecarHandle, SidecarWorker};
pub use web::WebDashboard;
pub use whatsapp::{ConnectionStatus, WhatsAppEngine};

/// Opens a URL in the user's default browser without blocking the caller.
pub fn open_url(url: &str) -> bool {
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .spawn()
            .is_ok()
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open").arg(url).spawn().is_ok()
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .is_ok()
    }
}
