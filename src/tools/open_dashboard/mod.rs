//! `open_dashboard` tool — opens the local Wasche web dashboard in the default browser.

pub mod args;
pub mod error;
pub mod executor;
pub mod output;

#[cfg(test)]
mod tests;

pub use args::OpenDashboardArgs;
pub use executor::execute;
