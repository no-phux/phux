//! Between core's types and the wire's, which are written twice on purpose.
//!
//! They have the same JSON, and a test in `phux-wire-fixtures` holds them to
//! it, so a value goes from one to the other through that. Keys are the same
//! bytes and skip it.

use phux_core::block as core;
use phux_protocol::v2 as wire;
use serde::Serialize;
use serde::de::DeserializeOwned;
use thiserror::Error;

/// A value one side has and the other can't hold. The two crates drifted
/// apart, or a row was damaged after it was read.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{what} is not what the other side has: {why}")]
pub struct Mismatch {
    /// The type it was to become.
    pub what: &'static str,
    /// Why it could not.
    pub why: String,
}

/// `value` as the other side's `T`.
pub(super) fn same<T: DeserializeOwned>(value: &impl Serialize) -> Result<T, Mismatch> {
    // Through a `Value`, which has no nesting limit of its own: the deepest
    // tab is past the one a text reader has.
    let told = serde_json::to_value(value).and_then(serde_json::from_value);
    told.map_err(|why| Mismatch {
        what: std::any::type_name::<T>(),
        why: why.to_string(),
    })
}

macro_rules! keys {
    ($($name:ident: $core:ty => $wire:ty;)*) => {$(
        pub(super) const fn $name(key: $core) -> $wire {
            <$wire>::from_bytes(*key.as_bytes())
        }
    )*};
}

keys! {
    host: core::HostKey => wire::HostKey;
    session: phux_core::SessionKey => wire::SessionKey;
    tab: core::TabKey => wire::TabKey;
    block: core::BlockKey => wire::BlockKey;
    operation: phux_core::OperationId => wire::OperationId;
    instance: phux_core::InstanceId => wire::InstanceId;
}

pub(super) const fn stamp(at: phux_core::Stamp) -> wire::Stamp {
    wire::Stamp(at.as_millis())
}
