//! Ports of a server's machine, reached from this one over a connection of
//! their own.
//!
//! [`Ports`] keeps them for a program that draws. `phux forward` has the
//! parts, as it also carries the other way and stops with what it started.

mod calls;
mod carry;
mod here;
mod ports;

pub use calls::{Answer, Calls, Failed};
pub use carry::to_here;
pub use here::{Here, How, Say};
pub use ports::{Ports, Said};
