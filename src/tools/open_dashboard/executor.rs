//! Execution logic for `open_dashboard`.

use crate::tools::{ToolContext, ToolOutput};

use super::{args::OpenDashboardArgs, output};

pub async fn execute(ctx: &ToolContext, _args: OpenDashboardArgs) -> ToolOutput {
    let url = format!("http://127.0.0.1:{}", ctx.web_port);
    // Avoid spawning a real browser window while running automated unit/integration tests.
    let launched = if cfg!(test) {
        true
    } else {
        crate::open_url(&url)
    };
    ToolOutput::ok(output::format_dashboard(&url, launched))
}
