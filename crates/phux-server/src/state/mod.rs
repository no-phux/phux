//! What every part of the server names: a connection, its limits, the clock
//! and the keys of new records.

mod client;
mod config;
mod org;

pub use client::ClientId;
pub use config::ApprovalLimits;
pub(crate) use org::OsKeys;
pub use org::now_stamp;
