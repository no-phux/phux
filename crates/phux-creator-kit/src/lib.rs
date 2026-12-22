//! Everything a creator needs to be tested, and everything to test one.
//!
//! - [`conformance`] runs the same checks against any creator: linked into
//!   the server or a program of its own, first-party or not.
//! - [`Host`] is the other side: a small core over an in-memory link.
//! - [`Linked`] puts a [`Creator`](phux_resource::creator::Creator) on the
//!   end of such a link, so both forms of the contract are tested by the
//!   same messages.
//! - [`toy`] has two linked creators: one that is typed into and one that is
//!   not.
//! - [`stand_in`] has two creators phux does not own. They know the messages
//!   and no phux type.
//!
//! To check a creator, describe it with a [`Subject`] and call
//! [`conformance::check`].

#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod conformance;
mod host;
mod link;
mod linked;
pub mod stand_in;
mod subject;
mod subjects;
pub mod toy;

pub use host::{Connected, Host, PATIENCE, Restart, StartTrouble, Stored, Use, owner};
pub use link::{Link, link};
pub use linked::Linked;
pub use subject::{Form, InputSample, MethodSample, On, Opens, Samples, Subject};
pub use subjects::{
    BoardSubject, EchoSubject, Outside, Program, StandInSubject, TimerSubject, tell,
};
