//! `search_message` tool — plain-text search across stored WhatsApp messages.

pub mod args;
pub mod error;
pub mod executor;
pub mod output;

#[cfg(test)]
mod tests;

pub use args::SearchMessageArgs;
pub use executor::execute;
