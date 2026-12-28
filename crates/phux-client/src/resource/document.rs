//! What `phux_resource_*` MCP tools take, whose schemas are their input schemas,
//! and what a wait gives.

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};

use super::wait::ExitReport;
use crate::agent::document::V1;

/// `phux resource wait --json` and `phux_resource_wait`.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ResourceWaitDocument<'a> {
    /// Document version.
    pub schema_version: V1,
    /// The resource waited on.
    pub resource: String,
    /// `exited`, `gone` or `timed_out`.
    #[schemars(schema_with = "wait_outcome")]
    pub outcome: &'static str,
    /// How the process ended, when it did.
    pub exit: Option<&'a ExitReport>,
    /// Whether the resource is still retained after its exit.
    pub retained: bool,
    /// Wall time from the start of the deadline.
    pub waited_ms: u64,
    /// Where to resume: pass it back as the next wait's `after`.
    pub cursor: Option<String>,
    /// A close may have been missed: a `gone` may hide an exit.
    pub evidence_lost: bool,
}

fn wait_outcome(_: &mut SchemaGenerator) -> Schema {
    json_schema!({ "type": "string", "enum": ["exited", "gone", "timed_out"] })
}

/// `phux_resource_show` and `phux_resource_methods`: one resource.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ResourceRequest {
    /// Resource selector. A direct id (`@N`, `host/@N`) is used as given, so a resource that
    /// already exited can still be named.
    pub target: String,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}

/// `phux_resource_wait`: a bounded wait on one resource's exit.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ResourceWaitRequest {
    /// Resource selector, as `phux_resource_show` takes.
    pub target: String,
    /// Give up after this many seconds, 1..=3600.
    #[schemars(range(min = 1, max = 3600))]
    pub timeout_secs: u64,
    /// The `cursor` a previous `phux_resource_wait` (or `phux watch`) returned.
    #[schemars(length(min = 3, max = 4096))]
    pub after: Option<String>,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}
