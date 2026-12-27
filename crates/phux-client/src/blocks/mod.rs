//! What every 2.0 command and tool shares: who is asking, that one block is
//! meant, and how a block is written as JSON.
//!
//! The words themselves are read by [`phux_protocol::v2::words`]. Which block
//! they mean now, only the server says (`RESOLVE`). Nothing here guesses:
//!
//! 1. Read the words ([`Phrase::read`](phux_protocol::v2::words::Phrase::read)),
//!    and take the place out of a command's or a tool's arguments
//!    ([`Place::take`](phux_protocol::v2::words::Place::take),
//!    [`PlaceArgs::take`](phux_protocol::v2::words::PlaceArgs::take)). A command
//!    or tool refuses every argument that is left and not its own.
//! 2. [`Asker::check`] refuses `self` and the like for a caller nobody
//!    confirmed, before anything is sent.
//! 3. [`only_one`] takes the server's one match, or lists them all.
//! 4. [`row`] is the JSON of a block, wherever one appears.
//!
//! [`Link`] is a connection that asks all of this, and keeps one session's
//! records for a client that draws. [`Computer`] is one that is kept, for a
//! program that never waits.

mod archived;
mod asker;
mod computer;
mod document;
pub mod forward;
mod launch;
mod line;
mod link;
mod only;
mod requests;
mod row;
mod same;
pub mod search;
mod sending;
mod upgrade;

pub use archived::{archived, from_archive};
pub use asker::{Asker, AskerError};
pub use computer::{Became, Computer, News, Once, Records, StandIn, State, Tries, Wake, Welcome};
pub use document::{COPY, LOOK, TREE};
pub use launch::terminal;
pub use link::{Link, LinkError};
pub use only::{Candidate, NotOne, only_one};
pub use requests::{DataRow, Upload};
pub use row::{BlockRow, Placed, RowOutcome, RowPlace, RowRef, Who, WhoKind, row};
pub use same::{NotTheSame, changes, read, same};
pub use sending::Sending;
pub use upgrade::{Upgraded, upgrade};
