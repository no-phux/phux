//! Windows and screens of a Mac, which has no private ones: a program that is
//! opened here is on the person's own screen, and its tile shows its window.
//!
//! - `desktop`: which windows there are, and opening and leaving programs.
//! - `screen`: pictures of one, and hands on it.
//! - `keys`: keys, as a Mac counts them.
//! - `tree`: what is in the windows of a program.
//! - `theirs`: one of them, from its start to its end.
//! - `allowed`: the two things that a person has to allow.

pub(crate) mod allowed;
mod desktop;
pub(crate) mod keys;
pub(crate) mod screen;
pub(crate) mod theirs;
mod tree;
