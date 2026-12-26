//! `manage_group_member` tool — real WhatsApp `@g.us` group membership actions.

pub mod args;
pub mod error;
pub mod executor;
pub mod output;

#[cfg(test)]
mod tests;

pub use args::ManageGroupMemberArgs;
pub use executor::execute;
