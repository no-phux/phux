//! The edge as a process of its own, beside the server that it belongs to.
//!
//! [`README.md`](../../README.md) has the whole of it: who says what, and what
//! happens when one of them ends.

mod edge;
mod guest;
pub mod hands;
mod hear;
mod left;
mod listens;
mod log;
pub mod log_words;
mod out;
mod paired;
mod push;
mod record;
mod seen;
mod start;
mod watch;
pub mod words;

pub use edge::{Around, Edge, Ended, serve};
pub use hear::Deaf;
pub use log::keep;
pub use seen::Seen;
pub use start::{handed, hide, main, near, out_of_environment};

#[cfg(test)]
mod tests;
