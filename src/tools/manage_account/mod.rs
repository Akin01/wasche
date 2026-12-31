//! `manage_account` tool — lifecycle and pairing actions for WhatsApp accounts.

pub mod args;
pub mod error;
pub mod executor;
pub mod output;

#[cfg(test)]
mod tests;

pub use args::ManageAccountArgs;
pub use executor::execute;
