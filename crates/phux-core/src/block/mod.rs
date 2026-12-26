//! The 2.0 model: everything on a screen or behind it is a [`Block`].
//!
//! A creator makes a block; core knows who made it, where it is and how it
//! ended, and never what it is. The records here are the stored shape and
//! the shared vocabulary: [`Session`], [`Tab`], [`Block`] and the requests
//! ([`Op`]) that change them. [`Model`] holds one host's records and answers
//! where a block is; [`Model::check`] names every record that breaks a rule.
//!
//! Nothing outside this module uses it yet. It stands beside the 1.x records
//! ([`crate::org`]) until the server moves over, so names that exist in both
//! are reached through this module and not re-exported from the crate root.
//!
//! # What survives a build that does not understand it
//!
//! | In a stored record | Kept by |
//! | --- | --- |
//! | An unknown creator, flavor or output | They are strings, so every value is ordinary data |
//! | An unknown field on a row, a split or a stack | [`Extra`] |
//! | An unknown field inside a value a row holds | [`Kept`] |
//! | An unknown choice | [`Open::Unknown`] |
//! | Options and saved state | [`Opaque`], which core never reads |
//!
//! [`BlockRef`] and [`Home`] are closed: they say *which* block and *where*,
//! so an unknown field in one is an error, not something to drop. So are the
//! choices the rules depend on: [`Home`], [`OnEnd`], [`Reach`], [`RunState`],
//! [`EndsWith`], [`CloseTarget`], [`LayoutNode`], [`Axis`] and
//! [`crate::SessionLifetime`]. A store that adds to one of these must raise
//! its minimum reader.
//!
//! Rows are written and read by [`write_row`] and [`read_row`].
//!
//! # Changing it
//!
//! [`apply`] turns one [`Command`] into everything it changes, or a
//! [`Refusal`] and nothing. The server commits [`Applied::transition`] to its
//! store, mirrors it with [`Model::commit`], then runs the effects.

mod busy;
mod check;
mod digest;
mod facts;
mod geometry;
mod ids;
mod index;
mod layout;
mod map;
mod model;
mod names;
mod narrow;
mod open;
mod ops;
mod party;
mod record;
mod request;
mod rule;
mod run;
mod session;
mod stored;

pub use busy::{Busy, KEPT_FOR_STOPPING, YOUNG_MS, YOUNG_PER_CALLER, YOUNG_PER_HOST, Young};
pub use facts::{EndsWith, Facts};
pub use geometry::neighbors;
pub use ids::{Alias, BlockRef, HostKey};
pub use layout::{
    Axis, LayoutError, LayoutNode, MAX_LAYOUT_DEPTH, Share, ShareError, Side, Split, Stack,
    StackError,
};
pub use model::{External, FORGET_IDS_AFTER_MS, Model, NoPosition, Rows};
pub use names::{CreatorName, ExternalId, FlavorName, FlavorRef, NameError, PluginId, TagName};
pub use open::{Extra, Kept, Opaque, Open};
pub use ops::{
    Applied, Caller, Closing, Command, Delta, Effect, Event, Fate, Given, Gone, Opened, RESERVED,
    Receipt, Refusal, Registered, Reply, Transition, Undo, answered, apply, means_something_else,
};
pub use party::{ActsFor, Attribution, Claim, Evidence, OutsideKind, Party, Reach, Role};
pub use record::{
    Block, Chosen, Detached, Home, MAX_BOUND_DEPTH, MAX_OPTIONS_BYTES, MAX_SAVED_BYTES, MAX_TAGS,
    OnEnd, Payload, Place, Why, unknown_needs,
};
pub use request::{
    Apart, ArrangedTab, Filled, NewBlock, NewStack, NewTab, Op, PlaceAt, RemoteEntry, StartNow,
    Withdrawn,
};
pub use rule::{Broken, Record, Rule};
pub use run::{CloseTarget, Outcome, Owed, PendingClose, PendingStop, Run, RunState, StopBy};
pub use session::{Session, Tab};
pub use stored::{MAX_ROW_NESTING, read_row, write_row};

pub use crate::keys::{BlockKey, CreatorGeneration, RunId, TabKey};
