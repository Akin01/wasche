//! `manage_campaign` tool — create, control, rename, duplicate, delete, and configure campaigns.

pub mod args;
pub mod error;
pub mod executor;
pub mod output;

#[cfg(test)]
mod tests;

pub use args::ManageCampaignArgs;
pub use executor::execute;
