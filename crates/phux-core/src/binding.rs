//! What a resource is bound to: the one answer to what its record's parent
//! means.

use crate::keys::ResourceKey;
use crate::org::Org;
use crate::resource::Resource;

impl Org {
    /// The resource `child` lives and dies with, while that is here.
    ///
    /// [`Provenance::parent`](crate::resource::Provenance::parent) says more
    /// than this: for a terminal it is only where it was opened from, and a
    /// damaged store may name anything there. Only a kind that can't be
    /// without a parent is bound to it, and only to one that can have
    /// children. Such a one is never bound itself, so what follows this ends
    /// after one step whatever is stored.
    #[must_use]
    pub fn bound_to(&self, child: &Resource) -> Option<ResourceKey> {
        let parent = child.provenance.parent?;
        let bound = child.kind.requires_parent() && self.resource(&parent)?.kind.can_parent();
        bound.then_some(parent)
    }
}
