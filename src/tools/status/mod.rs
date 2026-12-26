//! `status` tool — lists registered WhatsApp accounts with connection, sync, and contact counts.

pub mod args;
pub mod error;
pub mod executor;
pub mod output;

#[cfg(test)]
mod tests;

pub use args::StatusArgs;
pub use executor::execute;
