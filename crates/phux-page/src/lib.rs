//! Browser pages as blocks.
//!
//! One program holds all pages of a server ([`run`]). To the server it is a
//! creator like any other ([`phux_tile`] is its place there), says what it makes
//! ([`CREATOR`]), and what comes for a page it carries out in a browser of that
//! page's own. Neither the server nor a client knows a word about pages.
//!
//! - `page`: one page, from its browser's start to its end.
//! - `methods`: what can be asked of a page by name.
//! - `find`: looking for text in all of a page, and marking it there.
//! - `address`: where a page may go.
//! - `keys`: keys and the pointer, in the browser's words.
//! - `tools`: the browser's debugging protocol, over a pipe.
//! - `browser`: finding and starting one.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod address;
mod browser;
mod declare;
mod find;
mod keys;
mod methods;
mod page;
mod review;
mod tools;

pub use browser::Settings;
pub use declare::{CREATOR, FLAVOR, FORMAT, Options, declaration};
pub use page::run;
