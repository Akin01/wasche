//! `list_contact` tool — lists archived contacts or custom contact segments (`view: "groups"`).

pub mod args;
pub mod error;
pub mod executor;
pub mod output;

#[cfg(test)]
mod tests;

pub use args::ListContactArgs;
pub use executor::execute;
