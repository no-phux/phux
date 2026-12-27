//! `phux_rm` and `phux_relaunch`: schemas for `phux rm` and `phux relaunch`.

use phux_client::org::{RelaunchRequest, RmRequest};
use serde_json::Value;

use crate::cli_tools::typed_schema;
use crate::tools::ToolSpec;

/// The organization tools, in catalog order.
pub(crate) const SPECS: &[ToolSpec] = &[
    ToolSpec::verb("phux_rm", rm_schema),
    ToolSpec::verb("phux_relaunch", relaunch_schema),
];

fn rm_schema() -> Value {
    typed_schema::<RmRequest>(
        "phux_rm",
        "Remove a pane whose process has ended, or delete a session with no panes. A pane \
         that still runs, or a session that still has panes, is refused: stop it with \
         phux_kill first. Requires confirm=true.",
    )
}

fn relaunch_schema() -> Value {
    typed_schema::<RelaunchRequest>(
        "phux_relaunch",
        "Start a stopped pane again, with the command, directory, and environment it was \
         launched with, in the same session. Refused while it runs.",
    )
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[tokio::test]
    async fn both_tools_refuse_malformed_arguments_before_any_dial() {
        for (name, args) in [
            ("phux_rm", json!({ "target": "@1" })),
            (
                "phux_rm",
                json!({ "target": "@1", "confirm": true, "extra": 1 }),
            ),
            ("phux_relaunch", json!({})),
            ("phux_relaunch", json!({ "target": 3 })),
            ("phux_rm", json!({ "target": "", "confirm": true })),
        ] {
            assert!(
                crate::tools::call_registered(name, &args).await.is_err(),
                "{name} accepted {args}"
            );
        }
    }
}
