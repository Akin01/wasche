//! `list_campaign` tool — read campaigns, status, recipients, variables, runs, and delivery logs.

pub mod args;
pub mod error;
pub mod executor;
pub mod output;

#[cfg(test)]
mod tests;

pub use args::ListCampaignArgs;
pub use executor::execute;
