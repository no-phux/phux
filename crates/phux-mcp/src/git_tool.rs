//! `phux_git`: the `phux git` reads (`status`, `diff`, `log`, `branches`,
//! `pr`, `show`) over `CHECKOUT`, in-process through the same client helper
//! the CLI verb calls.

use phux_client::checkout::{GitArea, GitOp, GitRequest};
use phux_client::selector::format_terminal_id;
use phux_protocol::checkout::{CheckoutAnswer, CheckoutArea, CheckoutRequest};
use serde_json::{Value, json};

use crate::cli_tools::{typed_args, typed_schema};
use crate::tools::{
    ToolError, ToolSpec, parse_selector, resolve_kinded, socket_arg, transport_error,
};

pub(crate) const SPECS: &[ToolSpec] = &[ToolSpec::in_process("phux_git", schema, |args| {
    Box::pin(call(args))
})];

async fn call(args: &Value) -> Result<Value, ToolError> {
    let parsed = typed_args::<GitRequest>(args)?;
    let request = request(&parsed)?;
    let socket = socket_arg(args)?;
    let selector = parse_selector(&parsed.target)?;
    let target = resolve_kinded(&socket, &selector, false).await?;
    let answer = phux_client::checkout::checkout(&socket, &target.id, request)
        .await
        .map_err(|err| transport_error(&err, &socket, "git"))?;
    let refused = matches!(answer, CheckoutAnswer::Refused(_));
    let document = json!({
        "schema_version": 1,
        "terminal_id": format_terminal_id(&target.id),
        "answer": answer,
    });
    if refused {
        Err(ToolError::new(document.to_string()))
    } else {
        Ok(document)
    }
}

/// The wire request `parsed` names, checked before anything connects.
fn request(parsed: &GitRequest) -> Result<CheckoutRequest, ToolError> {
    let needed = |value: &Option<String>, key| {
        value
            .clone()
            .ok_or_else(|| ToolError::new(format!("`op` needs `{key}`")))
    };
    Ok(match parsed.op {
        GitOp::Status => CheckoutRequest::Status,
        GitOp::Diff => CheckoutRequest::Diff {
            path: needed(&parsed.path, "path")?,
            area: match parsed.area {
                None | Some(GitArea::Unstaged) => CheckoutArea::Unstaged,
                Some(GitArea::Staged) => CheckoutArea::Staged,
                Some(GitArea::Untracked) => CheckoutArea::Untracked,
            },
        },
        GitOp::Log => CheckoutRequest::Log {
            skip: parsed.skip.unwrap_or(0),
            limit: parsed.limit.unwrap_or(20),
            path: parsed.path.clone(),
        },
        GitOp::Branches => CheckoutRequest::Branches,
        GitOp::Pr => CheckoutRequest::PullRequest,
        GitOp::Show => CheckoutRequest::Show {
            sha: needed(&parsed.sha, "sha")?,
        },
    })
}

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
    use super::*;

    fn request(args: &Value) -> Result<CheckoutRequest, ToolError> {
        let mut args = args.clone();
        args["target"] = json!("@1");
        super::request(&typed_args(&args)?)
    }

    #[test]
    fn each_op_maps_to_its_checkout_request() {
        let diff = |area| CheckoutRequest::Diff {
            path: "a.rs".into(),
            area,
        };
        for (args, want) in [
            (json!({"op": "status"}), CheckoutRequest::Status),
            (
                json!({"op": "diff", "path": "a.rs"}),
                diff(CheckoutArea::Unstaged),
            ),
            (
                json!({"op": "diff", "path": "a.rs", "area": "staged"}),
                diff(CheckoutArea::Staged),
            ),
            (
                json!({"op": "log"}),
                CheckoutRequest::Log {
                    skip: 0,
                    limit: 20,
                    path: None,
                },
            ),
            (
                json!({"op": "log", "skip": 2, "limit": 5, "path": "src"}),
                CheckoutRequest::Log {
                    skip: 2,
                    limit: 5,
                    path: Some("src".into()),
                },
            ),
            (json!({"op": "branches"}), CheckoutRequest::Branches),
            (json!({"op": "pr"}), CheckoutRequest::PullRequest),
            (
                json!({"op": "show", "sha": "abcd"}),
                CheckoutRequest::Show { sha: "abcd".into() },
            ),
        ] {
            assert_eq!(request(&args).unwrap(), want, "{args}");
        }
        for bad in [
            json!({"op": "stage"}),
            json!({"op": "diff"}),
            json!({"op": "diff", "path": "a", "area": "conflicted"}),
            json!({"op": "show"}),
            json!({"op": "log", "limit": -1}),
            json!({"op": "log", "limit": 101}),
            json!({"op": "log", "path": 5}),
        ] {
            assert!(request(&bad).is_err(), "{bad}");
        }
    }
}
