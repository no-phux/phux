//! The commands, and what they have in common.

pub mod around;
pub mod cli;
pub mod consent;
pub mod doctor;
pub mod duration;
pub mod enroll;
pub mod host;
pub mod json_err;
pub mod link_error;
pub mod listening;
pub mod locked;
pub mod meeting;
pub mod native;
pub mod pair;
pub mod policy;
pub mod quote;
pub mod relay;
pub mod remote;
pub mod remote_target;
pub mod runtime;
pub mod satellite;
pub mod toml_registry;
pub mod web;
pub mod workload;

pub use cli::*;
pub use quote::sh_quote;
pub use runtime::{build_cli_runtime, cli_runtime};
