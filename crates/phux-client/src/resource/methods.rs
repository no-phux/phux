//! `phux resource methods` (ADR-0125): the kind catalog
//! ([`phux_protocol::kinds`]) intersected with a resource's kind and the
//! negotiated features.
//!
//! Discovery grants nothing; authorization stays at dispatch.

/// `schema_version` of the `resource methods --json` document.
pub const METHODS_SCHEMA_VERSION: u32 = 1;

#[cfg(test)]
mod tests {}
