//! What every program of phux has that makes tiles of pictures.
//!
//! Such a program holds all tiles of its kind for one server ([`run`]). It
//! registers at the socket as a creator like any other, keeps what it has
//! through an upgrade, and ends once nothing is left. What a tile is, a
//! [`Kind`] says: it is given orders and answers through its [`Voice`].
//!
//! - `door`: the connection to the server.
//! - `host`: which tile a line is for, and coming back after an upgrade.
//! - `folder`: what is kept on disk.
//! - `tile`: what a tile hears and says.
//! - `given`: the arguments of its methods, and content that it is to show.
//! - `picture`: the newest picture, when the server is ready for it.
//! - `hands`: what a person does in it.
//! - `keys`: keys by the names that scripts have for them.
//! - `program`: what a tile starts, and all that this starts.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod door;
mod folder;
pub mod given;
mod hands;
mod host;
mod keys;
mod picture;
mod program;
mod tile;

pub use folder::{complaints, log, tidy};
pub use hands::Hands;
pub use host::run;
pub use keys::{code, named, typed};
pub use picture::{LARGEST, Outlet};
pub use program::Program;
pub use tile::{Key, Kind, Order, Said, Voice, failed_at};
