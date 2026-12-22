//! The 2.0 edge: what stands between protocol 2 and [`phux_core::block`].
//!
//! Unfinished, compiled only with the `line2` feature, and reached by
//! nothing that runs. There is no connection here: these functions turn what
//! a client asked into what core takes, and what core did into what a client
//! is told.
//!
//! What a server must do that no message shape can show is in
//! [`phux_protocol::v2::rules`], with the name of the test for each.

mod convert;
mod events;
mod live;
mod view;

pub use convert::Mismatch;
pub use events::{Commit, Sent};
pub use live::{Followed, Live, MAX_REMEMBERED};
pub use view::{Moment, Viewer};
