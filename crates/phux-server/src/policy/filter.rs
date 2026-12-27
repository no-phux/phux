//! Filtering at the source (`docs/remote.md#who-can-do-what`).
//!
//! The rows whose result is assembled from several resources admit a scoped
//! grant that holds the row's verb anywhere, then return only what the grant
//! covers.
//!
//! - `ATTACH`: the `ATTACHED` snapshot keeps the Terminals, windows, and
//!   sessions the grant may `OBSERVE`.
//! - `GET_STATE { SERVER }`: the snapshot keeps what the grant may
//!   `INVENTORY`; the listener report, server-global data, needs Global.
//! - `SUBSCRIBE_EVENTS { terminal: None }`: each journaled event is delivered
//!   only when the grant may `OBSERVE` its Terminal (or the Terminal's
//!   parent); an event about no Terminal is server-global and needs Global.
//!
//! The owner's grant sees everything, so the owner socket filters nothing in
//! either mode.

use phux_protocol::ids::ResourceKey;

use super::GroupPoint;

/// Where a journaled event sits in the topology, stamped when it is recorded
/// so delivery and replay judge it without the state lock.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct EventSubject {
    /// The session holding the event's Terminal (or its parent) when the
    /// event was recorded; `None` when it was in no window.
    pub group: Option<GroupPoint>,
    /// The record key of the event's local Terminal when it was recorded.
    pub terminal_key: Option<ResourceKey>,
    /// The record key of that Terminal's local parent when it was recorded.
    pub parent_key: Option<ResourceKey>,
}
