//! One session of blocks, as every client sees it.
//!
//! Three things, kept apart:
//!
//! - **What the server has**: [`SessionView`], one read kept up to date by
//!   [`Update`]s. [`Mirror`] decides when to read again. Nothing here changes
//!   it otherwise.
//! - **What this client alone chose**: [`Own`], its focus, zoom, and the
//!   block in front of each stack. It names blocks and tabs by key, never by
//!   position, so no edit by anyone else can point it at something else.
//! - **What is on screen**: [`Screen`], worked out from those two and nothing
//!   else.
//!
//! To change something, a client sends a small [`Request`] through its
//! [`Port`] and waits for the update. It never edits a layout and has no way
//! to send one.
//!
//! [`rows`] lists every block, an agent without a terminal like any other,
//! and [`card`] describes one that this client can't draw.
//!
//! # The port
//!
//! Only stored records and the types in this module appear here, never a
//! wire message. What turns a protocol's messages into [`Read`] and
//! [`Update`], and a [`Request`] into one of its messages, is that protocol's
//! adapter, and nothing else has to change when the protocol does.

mod card;
mod list;
mod live;
mod mirror;
mod own;
mod port;
mod request;
mod screen;
mod view;

pub use card::{Action, Card, State, card};
pub use list::{Question, Row, questions, rows};
pub use live::{
    Activity, AnswerBy, Ask, AskForm, AskItem, AskOption, ClientRef, Down, DownWhy, InputLease,
    Live, Progress, Size, SizeOwner, SizeUnit, Status,
};
pub use mirror::{Heard, Mirror};
pub use own::Own;
pub use port::{At, BlockRead, Change, Port, Read, Rules, Torn, Update};
pub use request::Request;
pub use screen::{Screen, Spot};
pub use view::{Beside, SessionView, Step};
