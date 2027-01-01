//! Texts and pictures that somebody gave, as blocks.
//!
//! One program holds all documents of a server ([`run`]). To the server it is a
//! creator like any other ([`phux_tile`] is its place there), and says what it
//! makes ([`CREATOR`]). No document needs a browser or a folder of its own.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod declare;
mod document;

pub use declare::{CREATOR, FLAVOR, FORMATS, declaration};
pub use document::run;
