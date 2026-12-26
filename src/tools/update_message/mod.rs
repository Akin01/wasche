//! `update_message` tool — edits a sent message or changes its reaction, star, or pin state.

pub mod args;
pub mod error;
pub mod executor;
pub mod output;

#[cfg(test)]
mod tests;

pub use args::UpdateMessageArgs;
pub use executor::execute;
