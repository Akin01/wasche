//! `get_chat` tool — inspects one direct or group chat in detail.

pub mod args;
pub mod error;
pub mod executor;
pub mod output;

#[cfg(test)]
mod tests;

pub use args::GetChatArgs;
pub use executor::execute;
