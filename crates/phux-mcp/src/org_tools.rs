//! `phux_rm`, `phux_relaunch`, and `phux_organize`: schemas for `phux rm`,
//! `phux relaunch`, and `phux organize`.

use phux_client::org::{OrganizeRequest, RelaunchRequest, RmRequest};
use serde_json::Value;

use crate::cli_tools::typed_schema;
use crate::tools::ToolSpec;

/// The organization tools, in catalog order.
pub(crate) const SPECS: &[ToolSpec] = &[
    ToolSpec::verb("phux_rm", rm_schema),
    ToolSpec::verb("phux_relaunch", relaunch_schema),
    ToolSpec::verb("phux_organize", organize_schema),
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

fn organize_schema() -> Value {
    typed_schema::<OrganizeRequest>(
        "phux_organize",
        "Put every pane in the session it belongs in: panes join the session for their \
         repository, a repository with no session gets one, and a numbered session holding one \
         repository takes its name. Membership only; every process keeps running. Repository \
         matching decides unless the config sets `[organize] jev = true`; then TypeSafe's Jev \
         judges each pane from its name, title, directory, and repository (never screen \
         contents). \
         Returns the plan without changing anything unless apply=true; `phux organize --undo` \
         reverses an applied run.",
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
            ("phux_organize", json!({ "apply": "yes" })),
            ("phux_organize", json!({ "min_confidence": 2 })),
            ("phux_organize", json!({ "extra": 1 })),
            ("phux_relaunch", json!({ "target": 3 })),
            ("phux_rm", json!({ "target": "", "confirm": true })),
            ("phux_organize", json!({ "session": null })),
        ] {
            assert!(
                crate::tools::call_registered(name, &args).await.is_err(),
                "{name} accepted {args}"
            );
        }
    }

    /// The organize document matches its published schema, applied or not.
    #[test]
    fn the_organize_document_matches_its_published_schema() {
        use phux_client::organize::{Journal, JudgeKind, Plan, Report, Step, document};
        let plan = Plan {
            judge: JudgeKind::Heuristic,
            creates: Vec::new(),
            moves: Vec::new(),
            renames: Vec::new(),
            kept: Vec::new(),
        };
        let applied = Report {
            journal: Journal::new(),
            failures: vec![Step {
                step: "create web".to_owned(),
                code: "refused",
                message: "no".to_owned(),
            }],
            skipped: Vec::new(),
        };
        for applied in [None, Some(&applied)] {
            let doc = json!(document(&plan, applied, Some("no key"), applied.is_none()));
            crate::contract_tests::validate_output("phux_organize", &doc);
        }
    }
}
