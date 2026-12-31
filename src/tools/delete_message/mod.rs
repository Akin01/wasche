//! `delete_message` tool — deletes a message for me or revokes it for everyone.

pub mod args;
pub mod error;
pub mod executor;
pub mod output;

#[cfg(test)]
mod tests;

pub use args::DeleteMessageArgs;
pub use executor::execute;
