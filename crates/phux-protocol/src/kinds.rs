//! What a caller may do ([`Verb`]), and what the 1.x wire knows of each
//! [`ResourceKind`](crate::ids::ResourceKind).
//!
//! The kinds of 2.0 are what their creators declare
//! ([`Declaration`](crate::v2::Declaration)); nothing here is about them.

mod contracts;
mod gates;
mod verbs;

pub use contracts::{
    Delivery, KINDS, KindSpec, SpawnContract, StreamContract, codec_kind, kind_spec,
};
pub(crate) use contracts::{MAX_SPAWN_NATIVE_ID_BYTES, MAX_SPAWN_PROVIDER_BYTES};
pub use gates::{FeatureGate, method_named};
pub use verbs::{Verb, Verbs};
