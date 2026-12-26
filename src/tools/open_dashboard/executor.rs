//! Execution logic for `open_dashboard`.

use std::process::Command;

use crate::tools::{ToolContext, ToolOutput};

use super::{args::OpenDashboardArgs, output};

pub async fn execute(ctx: &ToolContext, _args: OpenDashboardArgs) -> ToolOutput {
    let url = format!("http://127.0.0.1:{}", ctx.web_port);
    // Avoid spawning a real browser window while running automated unit/integration tests.
    let launched = if cfg!(test) {
        true
    } else {
        open_url(&url)
    };
    ToolOutput::ok(output::format_dashboard(&url, launched))
}

fn open_url(url: &str) -> bool {
    #[cfg(target_os = "windows")]
    {
        Command::new("cmd").args(["/C", "start", "", url]).spawn().is_ok()
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open").arg(url).spawn().is_ok()
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Command::new("xdg-open").arg(url).spawn().is_ok()
    }
}
