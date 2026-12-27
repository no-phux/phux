//! `phux_git`: schemas for the `phux git` reads (`status`, `diff`, `log`,
//! `branches`, `pr`, `show`).

use phux_client::checkout::GitRequest;
use serde_json::{Value, json};

use crate::cli_tools::typed_schema;
use crate::tools::ToolSpec;

pub(crate) const SPECS: &[ToolSpec] = &[ToolSpec::verb("phux_git", schema)];

fn schema() -> Value {
    typed_schema::<GitRequest>(
        "phux_git",
        "Read the Git checkout a pane is in, resolved by the server from the pane's live working directory (a satellite pane reads that host's checkout). op: status (branch, upstream, changed files with line counts), diff (one file's patch; needs path, area defaults to unstaged), log (newest first; skip, limit, optional path), branches, pr (current branch's pull request and checks via the host's gh), show (one commit; needs sha). A typed refusal (not_a_repository, git_unavailable, no_pull_request, ...) is an error carrying the answer.",
    )
}

/// The `structuredContent` shape: the CLI's `phux git --json` document.
pub(crate) fn output_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "schema_version": { "type": "integer" },
            "terminal_id": { "type": "string" },
            "answer": { "type": "object", "description": "The typed checkout answer, tagged by `kind`." }
        },
        "required": ["answer"]
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[tokio::test]
    async fn an_op_that_is_none_and_a_range_that_is_too_wide_are_refused() {
        for (args, named) in [
            (json!({ "op": "stage" }), "`op`"),
            (
                json!({ "op": "diff", "path": "a", "area": "conflicted" }),
                "`area`",
            ),
            (json!({ "op": "log", "limit": -1 }), "`limit`"),
            (json!({ "op": "log", "limit": 101 }), "`limit`"),
            (json!({ "op": "log", "path": 5 }), "`path`"),
        ] {
            let mut args = args;
            args["target"] = json!("@1");
            let refused = crate::tools::call_registered("phux_git", &args).await;
            let why = refused.expect_err("refused");
            assert!(why.0.contains(named), "{args}: {why}");
        }
    }
}
