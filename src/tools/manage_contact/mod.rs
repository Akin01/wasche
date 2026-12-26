//! `manage_contact` tool — contacts and custom contact-group CRUD (not @g.us group chats).

pub mod args;
pub mod error;
pub mod executor;
pub mod output;

#[cfg(test)]
mod tests;

pub use args::ManageContactArgs;
pub use executor::execute;
