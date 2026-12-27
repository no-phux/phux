//! Killing a tab: what it reaches, and when it is refused with nothing sent.

use phux_protocol::ids::ResourceKey;
use phux_protocol::wire::frame::{
    ArrangementDoc, ArrangementGroup, ArrangementNode, EntryRef, EntryTarget,
};

use super::*;

fn entry(n: u8, key: ResourceKey) -> EntryRef {
    EntryRef::new([n; 16], EntryTarget::Member(key))
}
