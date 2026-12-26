//! `manage_profile` tool — inspect or update the linked account's own WhatsApp profile.

pub mod args;
pub mod error;
pub mod executor;
pub mod output;

#[cfg(test)]
mod tests;

pub use args::ManageProfileArgs;
pub use executor::execute;
