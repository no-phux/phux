//! Programs with windows as blocks.
//!
//! One program holds those of a server ([`run`]). To the server it is a creator
//! like any other ([`phux_tile`] is its place there), and says what it makes
//! ([`CREATOR`]). An [`APP`] on Linux is a screen of its own: a sway that draws
//! into memory, with one program or whatever a terminal starts there. Nothing of
//! it is on the screen of whoever sits at this computer. A [`SCREEN`] is exactly
//! that one, and a [`WINDOW`] is one that is on it. A Mac has no private
//! screens, so there an [`APP`] is a program on the person's own.
//!
//! - `run`: the program that holds them all.
//! - `view`: what each of them is: a film, and hands on it.
//! - `methods`: what can be asked of it by name.
//! - `desk`: one on the screen of whoever sits here, and `notice`, which tells
//!   them.
//! - `linux` and `mac`: how each system does it.
//! - `open`: having one made, from any other program.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod declare;
mod open;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod mac;

mod desk;
mod methods;
mod notice;
mod run;
mod view;

pub use declare::{APP, CREATOR, ENDS_WITH, ENV, FORMAT, Of, Options, SCREEN, WINDOW};
pub use open::{app, screen, window};
pub use run::run;
