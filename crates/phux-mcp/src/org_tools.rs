//! `phux_rm`, `phux_relaunch`, and `phux_organize`: the organization edits
//! `phux rm`, `phux relaunch`, and `phux organize` make, over
//! [`phux_client::org`] and [`phux_client::organize`]. Each returns the
//! document the CLI prints under `--json`.
//!
//! A target is a key prefix (`^ab23cd`) resolved against the records, a
//! session name, or any other selector resolved against a fresh snapshot to
//! one Terminal and then to the record executing as it.

use phux_client::attach::connection::Connection;
use phux_client::org::{
    self, CommittedDocument, KeyMatch, KeyNames, OrgError, OrgInventory, OrganizeRequest,
    RelaunchRequest, RmRequest,
};
use phux_client::selector::Selector;
use phux_protocol::wire::frame::{OrgFilter, ResourceRecord, SessionRecord};
use serde_json::{Value, json};

use crate::cli_tools::{typed_args, typed_schema};
use crate::tools::{ToolError, ToolSpec, parse_selector, socket_arg};

/// The organization tools, in catalog order.
pub(crate) const SPECS: &[ToolSpec] = &[
    ToolSpec::in_process("phux_rm", rm_schema, |args| Box::pin(rm(args))),
    ToolSpec::in_process("phux_relaunch", relaunch_schema, |args| {
        Box::pin(relaunch(args))
    }),
    ToolSpec::in_process("phux_organize", organize_schema, |args| {
        Box::pin(organize(args))
    }),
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

/// `phux_organize`: what `phux organize --json` prints.
async fn organize(args: &Value) -> Result<Value, ToolError> {
    use phux_client::organize::{self, Options};
    let request = typed_args::<OrganizeRequest>(args)?;
    let socket = socket_arg(args)?;
    let mut conn = Connection::connect(&socket).await?;
    let (judge, key_error) = organize::request_judge(request.offline).await;
    let options = Options {
        session: request.session,
        judge,
        min_confidence: request
            .min_confidence
            .unwrap_or(organize::DEFAULT_MIN_CONFIDENCE),
        jev_timeout: organize::JEV_TIMEOUT,
    };
    let host = phux_config::instance::local_host_name();
    let dry_run = !request.apply;
    let mut outcome = organize::run(&mut conn, Some(&host), &options, dry_run)
        .await
        .map_err(|err| ToolError::new(format!("organize: {err} ({})", err.code())))?;
    drop(conn);
    outcome.judge_error = outcome.judge_error.or(key_error);
    Ok(json!(organize::document(
        &outcome.plan,
        outcome.applied.as_ref(),
        outcome.judge_error.as_deref(),
        dry_run,
    )))
}

/// What a target names.
enum Target {
    Session(SessionRecord),
    Resource(ResourceRecord),
}

fn org_error(verb: &str, err: &OrgError) -> ToolError {
    ToolError::new(format!("{verb}: {err} ({})", err.code()))
}

async fn records(conn: &mut Connection, verb: &str) -> Result<OrgInventory, ToolError> {
    org::fetch(conn, OrgFilter::All, 1)
        .await
        .map_err(|err| org_error(verb, &err))
}

async fn resolve(
    conn: &mut Connection,
    inventory: &OrgInventory,
    text: &str,
    verb: &str,
) -> Result<Target, ToolError> {
    let parsed = parse_selector(text)?;
    match &parsed {
        Selector::Key(prefix) => {
            return match inventory.resolve_key_prefix(prefix) {
                Ok(KeyMatch::Session(record)) => Ok(Target::Session(record)),
                Ok(KeyMatch::Resource(record)) => Ok(Target::Resource(record)),
                Err(err) => Err(org_error(verb, &err)),
            };
        }
        Selector::Session(name) => {
            if let Some(record) = inventory.session_named(name) {
                return Ok(Target::Session(record.clone()));
            }
        }
        _ => {}
    }
    let (snapshot, degradation) = phux_client::state::get_state_on(conn).await?.into_parts();
    let ids = phux_client::state::resolve_targets_on(conn, &parsed, &snapshot)
        .await
        .map_err(|err| crate::tools::agent_resolve_error(&err))?;
    let [id] = ids.as_slice() else {
        if ids.is_empty() {
            let miss = phux_client::selector::Miss::new(&parsed, &snapshot, degradation);
            return Err(crate::tools::missed(text, &miss));
        }
        return Err(ToolError::new(format!(
            "'{text}' names {} panes; {verb} takes one",
            ids.len()
        )));
    };
    inventory
        .resource_by_live(id)
        .cloned()
        .map(Target::Resource)
        .ok_or_else(|| ToolError::new(format!("{text} has no record on this server")))
}

/// `^` and the shortest prefix of `key` no other record of `inventory`
/// shares, the display `phux rm` and `phux relaunch` print ([`KeyNames`]).
fn key_text(inventory: &OrgInventory, key: [u8; 16]) -> String {
    KeyNames::of_inventory(inventory).display(key)
}

/// `phux_rm`: what `phux rm --json` prints.
async fn rm(args: &Value) -> Result<Value, ToolError> {
    let RmRequest { target, .. } = typed_args(args)?;
    let socket = socket_arg(args)?;
    let mut conn = Connection::connect(&socket).await?;
    let inventory = records(&mut conn, "rm").await?;
    let (result, key) = match resolve(&mut conn, &inventory, &target, "rm").await? {
        Target::Session(record) => (
            org::delete_session(&mut conn, record.key).await,
            key_text(&inventory, *record.key.as_bytes()),
        ),
        Target::Resource(record) => (
            org::remove_resource(&mut conn, record.key).await,
            key_text(&inventory, *record.key.as_bytes()),
        ),
    };
    drop(conn);
    let committed = result.map_err(|err| org_error("rm", &err))?;
    Ok(json!(CommittedDocument::new(
        "rm", &target, &key, &committed
    )))
}

/// `phux_relaunch`: what `phux relaunch --json` prints.
async fn relaunch(args: &Value) -> Result<Value, ToolError> {
    let RelaunchRequest { target, .. } = typed_args(args)?;
    let socket = socket_arg(args)?;
    let mut conn = Connection::connect(&socket).await?;
    let inventory = records(&mut conn, "relaunch").await?;
    let record = match resolve(&mut conn, &inventory, &target, "relaunch").await? {
        Target::Resource(record) => record,
        Target::Session(record) => {
            return Err(ToolError::new(format!(
                "relaunch: {target} is session {}; relaunch takes a pane",
                phux_protocol::text::quoted(&record.name)
            )));
        }
    };
    let key = key_text(&inventory, *record.key.as_bytes());
    let result = org::relaunch(&mut conn, record.key).await;
    drop(conn);
    let committed = result.map_err(|err| org_error("relaunch", &err))?;
    Ok(json!(CommittedDocument::new(
        "relaunch", &target, &key, &committed
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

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
