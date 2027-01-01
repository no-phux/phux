//! What a server starts with for others to come in, and how it lets nobody
//! stay whose record was taken back.

mod config;
pub mod listeners;
pub mod posture;
mod process_env;
pub mod revocation;
mod services;
mod startup;
mod workload_auth;

pub use config::ServerError;
use listeners::DISABLE_AUTO_LISTEN_ENV;
pub use listeners::Home;
pub use process_env::ServerEnv;

#[cfg(test)]
mod tests;
