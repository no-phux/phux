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
//! [`Port`] and hears an [`Outcome`]. It never edits a layout and has no way
//! to send one. A block it opens gets the keyboard when it arrives, without
//! the client keeping track ([`Own::asked`]).
//!
//! [`Screen::tile`] turns the shares into rectangles, in cells or pixels.
//! [`HostView`] is every session of a host, followed by the same [`Mirror`].
//!
//! [`Mirror::news`] says what a person should hear about, and
//! [`Live::unseen`] what they have not looked at yet.
//!
//! [`rows`] lists every block, an agent without a terminal like any other,
//! and [`card`] describes one that this client can't draw.
//!
//! # Not here
//!
//! Output, typing, claiming a size and asking to be the only one who types
//! belong to an open view of one block, not to a session. Here is only who
//! holds the last two now ([`Live`]).
//!
//! # The port
//!
//! Only stored records and the types in this module appear here, never a
//! wire message. What turns a protocol's messages into [`Read`] and
//! [`Update`], and a [`Request`] into one of its messages, is that protocol's
//! adapter, and nothing else has to change when the protocol does. The one for
//! today's 1.x servers is [`compat1`].

mod ask;
mod card;
pub mod compat1;
mod host;
mod list;
mod live;
mod mirror;
mod news;
mod outcome;
mod own;
mod port;
mod request;
mod screen;
mod tile;
mod view;

pub use ask::{AnswerBy, Ask, AskAnswer, AskForm, AskItem, AskOption, AskReply, NotAnAnswer};
pub use card::{Action, Card, State, card, title};
pub use host::{
    ClientLine, HostChange, HostLine, HostRead, HostUpdate, HostView, Link, SessionLine,
};
pub use list::{Question, Row, questions, rows};
pub use live::{
    Activity, ClientRef, Down, DownWhy, Happened, Holder, InputLease, Live, Progress, Size,
    SizeOwner, SizeUnit, Status, Unseen,
};
pub use mirror::{Followed, Heard, Mirror};
pub use news::{News, Notes, Told};
pub use outcome::{Closing, Done, Made, NotDone, Outcome, Refused};
pub use own::{Own, Then};
pub use port::{At, BlockRead, Change, Left, LeftWhy, Port, Read, Rules, Showing, Torn, Update};
pub use request::{OpenStack, OpenTab, Opening, Request};
pub use screen::{Screen, Spot};
pub use tile::{Area, Divider, Measure, Tile, Tiles};
pub use view::{Beside, MOST_LEFT, SessionView, Step, TakenAlong};
