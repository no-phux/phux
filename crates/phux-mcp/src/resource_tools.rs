//! The `phux_resource_*` tools: one resource's record, the methods it
//! answers here, and a bounded wait on its exit. A wait timeout is a result,
//! not a tool error.

use phux_client::resource::document::{ResourceRequest, ResourceWaitRequest};
use serde_json::Value;

use crate::cli_tools::typed_schema;
use crate::tools::ToolSpec;

/// The resource tools, in catalog order.
pub(crate) const SPECS: &[ToolSpec] = &[
    ToolSpec::verb("phux_resource_show", show_schema),
    ToolSpec::verb("phux_resource_wait", wait_schema),
    ToolSpec::verb("phux_resource_methods", methods_schema),
];

fn show_schema() -> Value {
    typed_schema::<ResourceRequest>(
        "phux_resource_show",
        "Read one resource. A full ^KEY reads the durable current activation (schema 2), even after engine retirement or receipt eviction; removal or scope filtering means absence. Other selectors preserve live-engine inspection (schema 1): kind, parent, lifecycle, how a retained process exited, process facts (pid, foreground process group, cwd, prompt state), input-lease holder, tags, agent record, and OSC 7501 program status. Read-only; the document `phux resource show --json` prints.",
    )
}

fn wait_schema() -> Value {
    typed_schema::<ResourceWaitRequest>(
        "phux_resource_wait",
        "Wait until a resource's process exits, race-free. Always bounded: `timeout_secs` is required (1..=3600). Returns `outcome` (exited, gone, or timed_out), the exit status or signal, whether the resource is still retained, and a `cursor`; pass the cursor back as `after` to resume without missing an exit. A timeout is a result, not a tool error. The document `phux resource wait --json` prints.",
    )
}

fn methods_schema() -> Value {
    typed_schema::<ResourceRequest>(
        "phux_resource_methods",
        "List the methods a resource answers on this server: each method's verb, whether it changes state, and whether it is available here, or why not (feature_unadvertised, wrong_kind, transport, unimplemented). Listing grants nothing. The document `phux resource methods --json` prints.",
    )
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[tokio::test]
    async fn the_wait_refuses_an_unbounded_or_malformed_call() {
        for args in [
            json!({ "target": "@7" }),
            json!({ "target": "@7", "timeout_secs": 0 }),
            json!({ "target": "@7", "timeout_secs": 3601 }),
            json!({ "target": "@7", "timeout_secs": 5, "extra": true }),
        ] {
            let refused = crate::tools::call_registered("phux_resource_wait", &args).await;
            let why = refused.expect_err("refused");
            assert!(!why.0.contains("could not execute"), "{args}: {why}");
        }
    }

    /// Every method entry, available or not, matches the published schema.
    #[test]
    fn a_methods_document_matches_its_published_schema() {
        use phux_client::resource::methods::{Negotiated, ResourceMethods, availability};
        use phux_protocol::caps::{ServerFeatureExt2Set, ServerFeatureExtSet, ServerFeatureSet};
        use phux_protocol::ids::{ResourceId, ResourceKind};
        let negotiated = Negotiated {
            features: ServerFeatureSet::new(),
            features_ext: ServerFeatureExtSet::new(),
            features_ext2: ServerFeatureExt2Set::new(),
            owner_uds: false,
        };
        let report = ResourceMethods {
            resource: ResourceId::local(7),
            kind: ResourceKind::Terminal,
            methods: availability(ResourceKind::Terminal, negotiated),
        };
        let doc = crate::contracts::result_document(report.to_json());
        crate::contract_tests::validate_output("phux_resource_methods", &doc);
    }
}
