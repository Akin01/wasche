//! `update_chat_setting` tool — read/unread, archive, pin, mute, and disappearing settings.

pub mod args;
pub mod error;
pub mod executor;
pub mod output;

#[cfg(test)]
mod tests;

pub use args::UpdateChatSettingArgs;
pub use executor::execute;
