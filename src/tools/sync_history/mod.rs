//! `sync_history` tool — requests older messages for one chat or full account history.

pub mod args;
pub mod error;
pub mod executor;
pub mod output;

#[cfg(test)]
mod tests;

pub use args::SyncHistoryArgs;
pub use executor::execute;
