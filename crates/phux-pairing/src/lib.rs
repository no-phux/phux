//! The commands that pair computers and say who may come in, for `phux` and for
//! the edge by itself.
//!
//! They work on files and dial other computers. What they need of the phux
//! around them is in [`commands::around`].

#![forbid(unsafe_code)]
#![expect(
    clippy::print_stderr,
    reason = "what the commands report; stderr is for that"
)]

// usage 7's derive output names the package, even when Cargo calls it `usage`.
extern crate usage as usage_rs;

// First, so `outln!` is in scope for every module below.
#[macro_use]
pub mod output;

pub mod argv;
pub mod commands;
pub mod exit_codes;
pub mod program;
