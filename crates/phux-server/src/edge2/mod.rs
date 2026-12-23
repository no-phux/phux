//! The 2.0 edge: what stands between protocol 2 and [`phux_core::block`].
//!
//! Unfinished, compiled only with the `line2` feature, and reached by
//! nothing that runs. There is no connection here: these functions turn what
//! a client asked into what core takes, and what core did into what a client
//! is told.
//!
//! # Before anything serves this
//!
//! A viewer must never learn the key or the name of a block it can't see,
//! and a view with its events must be what a new read gives. Nothing may
//! answer a client from here unless the tests of both pass:
//! `view_plus_events_equals_a_fresh_view`, which looks for hidden keys and
//! names in everything it is told, and
//! `a_refusal_names_nothing_its_reader_can_not_see`
//! (`crates/phux-server/tests/edge2`).
//!
//! What a server must do that no message shape can show is in
//! [`phux_protocol::v2::rules`], with the name of the test for each.

mod answer;
mod convert;
mod events;
mod given;
mod live;
mod resolve;
mod seen;
mod view;

pub use answer::{No, applied};
pub use convert::Mismatch;
pub use events::{Commit, Sent};
pub use given::{Asked, Unfit};
pub use live::{Followed, Live, MAX_REMEMBERED};
pub use resolve::{Asker, Meant, resolve};
pub use seen::Viewer;
pub use view::Moment;
