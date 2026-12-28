//! The features of a 1.x server that a client asks for by the name of a method
//! before it relies on them.

use crate::caps::{
    ServerFeature, ServerFeatureExt, ServerFeatureExt2, ServerFeatureExt2Set, ServerFeatureExtSet,
    ServerFeatureSet,
};

/// The bit that says a server has a method, in the word of `HELLO_OK` it is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeatureGate {
    /// In `features`.
    Features(ServerFeature),
    /// In `features_ext`.
    Ext(ServerFeatureExt),
    /// In `features_ext2`.
    Ext2(ServerFeatureExt2),
}

impl FeatureGate {
    /// Whether a server that says these has it. This is not a permission.
    #[must_use]
    pub const fn advertised(
        self,
        features: ServerFeatureSet,
        features_ext: ServerFeatureExtSet,
        features_ext2: ServerFeatureExt2Set,
    ) -> bool {
        match self {
            Self::Features(feature) => features.contains(feature),
            Self::Ext(feature) => features_ext.contains(feature),
            Self::Ext2(feature) => features_ext2.contains(feature),
        }
    }
}

/// The gate of the method `name`. `None`: no client asks for that one.
#[must_use]
pub fn method_named(name: &str) -> Option<FeatureGate> {
    use FeatureGate::{Ext, Ext2, Features};
    Some(match name {
        "AGENT_OFFER" => Ext(ServerFeatureExt::ForwardAgent),
        "AGENT_SESSION_ENDPOINT" => Ext2(ServerFeatureExt2::AgentSessionEndpoint),
        "ARRANGEMENT_LOCK" => Ext(ServerFeatureExt::TabLock),
        "CHECKOUT" => Ext(ServerFeatureExt::Checkout),
        "FORWARD_LISTEN" => Ext2(ServerFeatureExt2::ForwardRegistry),
        "FORWARD_OPEN" => Ext(ServerFeatureExt::ForwardTcp),
        "HOST_CHECKLIST" => Ext(ServerFeatureExt::HostChecklist),
        "LIST_DIRECTORY" => Features(ServerFeature::ListDirectory),
        "MIRROR" => Ext(ServerFeatureExt::Mirrors),
        "PATH_QUERY" => Ext(ServerFeatureExt::PathQuery),
        _ => return None,
    })
}
