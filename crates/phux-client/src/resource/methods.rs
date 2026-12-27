//! `phux resource methods` (ADR-0125): the kind catalog
//! ([`phux_protocol::kinds`]) intersected with a resource's kind and the
//! negotiated features.
//!
//! Discovery grants nothing; authorization stays at dispatch.

/// `schema_version` of the `resource methods --json` document.
pub const METHODS_SCHEMA_VERSION: u32 = 1;

#[cfg(test)]
mod tests {
    use phux_protocol::caps::{ServerFeature, ServerFeatureExt};
    use phux_protocol::ids::{SessionId, WindowId};
    use phux_protocol::kinds::{Carrier, FeatureGate, SERVER_METHODS};
    use phux_protocol::wire::info::{ResourceInfo, SessionSnapshot};

    use super::*;
    use crate::testkit::{ScriptSpec, serve_one};

}
