//! `get_message` tool — reads stored chat history or context around a message/timestamp.

pub mod args;
pub mod error;
pub mod executor;
pub mod output;

#[cfg(test)]
mod tests;

pub use args::GetMessageArgs;
pub use executor::execute;
