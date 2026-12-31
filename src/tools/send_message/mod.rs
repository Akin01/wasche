//! `send_message` tool — sends text, an attachment, or both together with optional quoting.

pub mod args;
pub mod error;
pub mod executor;
pub mod output;

#[cfg(test)]
mod tests;

pub use args::SendMessageArgs;
pub use executor::execute;
