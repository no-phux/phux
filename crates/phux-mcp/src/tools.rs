//! The phux tool catalog, `tools/call` dispatch, and the shared argument
//! helpers.
//!
//! A tool that asks the server is its CLI verb ([`crate::verb`]); the residue
//! that makes more of it is named in `crate::tool_table`.
//! A tool returns a JSON `Value` or a [`ToolError`], which becomes a
//! `tools/call` result with `isError: true`, never a crash.

#![allow(
    clippy::similar_names,
    reason = "argv and parsed args are deliberately adjacent in canonical CLI adapters"
)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use phux_client::attach::AttachError;
use phux_client::contract::{Refusal, error_document, transport_refusal};
use phux_client::selector::{self, Selector};
use serde_json::{Value, json};

use crate::cli_adapter::CliAdapter;

pub(crate) mod document;

include!("tools/errors.rs");
include!("tools/catalog.rs");
include!("tools/dispatch.rs");
include!("tools/input.rs");
include!("tools/lifecycle.rs");
include!("tools/parsing.rs");
include!("tools/tests.rs");
include!("tools/error_tests.rs");

/// Longest `timeout_secs` any bounded tool accepts. A tool call that never
/// returns wedges its host, so no bounded tool has an unbounded mode.
pub(crate) const MAX_TIMEOUT_SECS: u64 = 3600;

/// The `timeout_secs` argument of a bounded tool.
///
/// An integer from 1 to [`MAX_TIMEOUT_SECS`]; `default` when absent, or
/// required when `default` is `None`.
pub(crate) fn bounded_timeout_secs(args: &Value, default: Option<u64>) -> Result<u64, ToolError> {
    let out_of_range = || {
        ToolError::new(format!(
            "`timeout_secs` must be an integer in 1..={MAX_TIMEOUT_SECS}"
        ))
    };
    args.get("timeout_secs").map_or_else(
        || default.ok_or_else(out_of_range),
        |value| {
            value
                .as_u64()
                .filter(|secs| (1..=MAX_TIMEOUT_SECS).contains(secs))
                .ok_or_else(out_of_range)
        },
    )
}
