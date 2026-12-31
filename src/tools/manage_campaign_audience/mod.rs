//! `manage_campaign_audience` tool — campaign recipients, attachments, and sender pooling.

pub mod args;
pub mod error;
pub mod executor;
pub mod output;

#[cfg(test)]
mod tests;

pub use args::ManageCampaignAudienceArgs;
pub use executor::execute;
