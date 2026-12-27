//! Browser pages as blocks.
//!
//! One program holds all pages of a server ([`run`]). To the server it is a
//! creator like any other: it registers at the socket, says what it makes
//! ([`CREATOR`]), and what comes for a page it carries out in a browser of
//! that page's own. Neither the server nor a client knows a word about pages.
//!
//! - `door`: the connection to the server, and coming back after an upgrade.
//! - `host`: which page a line is for.
//! - `folder`: what is kept on disk.
//! - `page`: one page, from its browser's start to its end.
//! - `document`: a text or a picture, which needs no browser.
//! - `methods`: what can be asked of a page by name.
//! - `address`: where a page may go.
//! - `keys`: keys and the pointer, in the browser's words.
//! - `open`: having one made, from any other program.
//! - `tools`: the browser's debugging protocol, over a pipe.
//! - `browser`: finding and starting one.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod address;
mod browser;
mod declare;
mod document;
mod door;
mod folder;
mod host;
mod keys;
mod methods;
mod open;
mod page;
mod tools;

pub use browser::{Settings, is_browser};
pub use declare::{CREATOR, DOCUMENT, FLAVOR, FORMAT, Options};
pub use document::{FORMATS, HTML, KEPT_BYTES, WRITE};
pub use host::run;
pub use open::{document, opening, showing};
