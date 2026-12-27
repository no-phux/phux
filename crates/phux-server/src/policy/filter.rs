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
