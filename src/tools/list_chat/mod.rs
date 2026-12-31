//! `list_chat` tool — finds direct and group chats in the local archive.

pub mod args;
pub mod error;
pub mod executor;
pub mod output;

#[cfg(test)]
mod tests;

pub use args::ListChatArgs;
pub use executor::execute;
