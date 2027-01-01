//! The edge as a process of its own, beside the server that it belongs to.
//!
//! [`README.md`](../../README.md) has the whole of it: who says what, and what
//! happens when one of them ends.

mod edge;
mod guest;
pub mod hands;
mod hear;
mod seen;
mod watch;
pub mod words;

pub use edge::{Edge, Ended, serve};
pub use seen::Seen;

#[cfg(test)]
mod tests;
