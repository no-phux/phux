//! Programs with windows as blocks.
//!
//! One program holds those of a server ([`run`]). To the server it is a creator
//! like any other ([`phux_tile`] is its place there), and says what it makes
//! ([`CREATOR`]). Each block is a screen of its own: a sway that draws into
//! memory, with one program or whatever a terminal starts there. Nothing of it
//! is on the screen of whoever sits at this computer.
//!
//! - `app`: one such screen, from its start to its end.
//! - `private`: starting it, and what a program needs to be on it.
//! - `methods`: what can be asked of it by name.
//! - `wayland`: being a client of a screen: its pictures, a pointer, a
//!   keyboard, the clipboard.
//! - `sway`: its size and its windows.
//! - `tree`: what is in its windows, by role and name.
//! - `keys`: keys, as such a keyboard has them.
//! - `picture`: pixels as a picture.
//! - `open`: having one made, from any other program.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod declare;
mod open;

#[cfg(target_os = "linux")]
mod app;
#[cfg(target_os = "linux")]
mod keys;
#[cfg(target_os = "linux")]
mod methods;
#[cfg(target_os = "linux")]
mod picture;
#[cfg(target_os = "linux")]
mod private;
#[cfg(target_os = "linux")]
mod sway;
#[cfg(target_os = "linux")]
mod tree;
#[cfg(target_os = "linux")]
mod wayland;

#[cfg(target_os = "linux")]
pub use app::run;
pub use declare::{APP, CREATOR, ENDS_WITH, ENV, FORMAT, Options};
pub use open::app;
