//! Screens on Linux: one that nobody sits at for each program, and the person's
//! own.
//!
//! - `app`: a screen of its own, from its start to its end.
//! - `private`: starting it, and what a program needs to be on it.
//! - `sway`: its size and its windows.
//! - `tree`: what is in its windows, by role and name.
//! - `theirs`: the screen of whoever sits here.
//! - `wayland`: being a client of a screen: its pictures, a pointer, a
//!   keyboard, the clipboard.
//! - `keys`: keys, as such a keyboard has them.
//! - `picture`: pixels as a picture.

pub(crate) mod app;
pub(crate) mod keys;
mod picture;
mod private;
mod sway;
pub(crate) mod theirs;
mod tree;
pub(crate) mod wayland;
