//! Whom the policy admits, with which grant, and what a grant may say
//! (`docs/remote.md#who-can-do-what`).

use std::sync::Arc;

use phux_protocol::policy::TransportType;
use phux_protocol::scope::TerminalScopeSet;

use super::{Authority, ConnectionGrant, PolicyPosture, PostureError, PostureInputs, ScopedPolicy};
use crate::workload::{ReloadingWorkloadRegistry, WorkloadRegistry};

include!("tests/engines.rs");
include!("tests/grant_edge_cases.rs");
