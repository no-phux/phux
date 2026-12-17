//! `phux rm`, `relaunch`, `restore`, `mv` into a session, and `rename` of a
//! pane: the organization verbs, over
//! [`phux_client::org`].
//!
//! Each verb resolves its target to one session or resource record: a key
//! prefix (`^ab23cd`) against the records, a session name against the
//! session records, and every other selector against a fresh snapshot, then
//! to the record executing as the one Terminal it names. Every verb needs a
//! server that advertises `ORGANIZATION`.

use std::path::PathBuf;
use std::process::ExitCode;

use phux_client::attach::connection::Connection;
use phux_client::org::{self, KeyMatch, KeyNames, OrgError, OrgInventory};
use phux_client::selector::{self, Selector};
use phux_protocol::ids::{ResourceKey, SessionKey};
use phux_protocol::wire::frame::{Committed, OrgFilter, ResourceRecord, SessionRecord};

use crate::commands::confirm;
use crate::commands::ctx;
use crate::commands::json_err::{Refusal, codes};
use crate::commands::server_target::ServerSpec;
use crate::output::quoted;

/// Schema of every result document these verbs print under `--json`.
const SCHEMA_VERSION: u8 = 1;

/// What a target names.
#[derive(Debug, Clone)]
pub(crate) enum Target {
    /// A session record.
    Session(SessionRecord),
    /// A resource record.
    Resource(ResourceRecord),
}

mod lock;
mod raw_relaunch;
mod reboot;
mod restore_report;
mod targeting;
pub(crate) use lock::run_lock;
pub(crate) use reboot::run_reboot_check;
pub(crate) use targeting::resolve;
use targeting::{key_text, records};

/// One finished organization edit as `--json` prints it.
fn committed_document(
    verb: &str,
    target: &str,
    key: &str,
    committed: &Committed,
) -> serde_json::Value {
    serde_json::json!({
        "schema_version": SCHEMA_VERSION,
        "verb": verb,
        "target": target,
        "key": key,
        "revision": committed.revision.get(),
        "terminal_id": committed
            .target
            .as_ref()
            .map(|live| phux_client::selector::format_terminal_id(&live.resource)),
    })
}

/// Run `body` on a fresh connection to the server `socket` names.
fn run_on<F>(socket: Option<PathBuf>, verb: &str, json: bool, body: F) -> ExitCode
where
    F: AsyncFnOnce(&mut Connection) -> Result<ExitCode, Refusal>,
{
    run_on_server(ServerSpec::local(socket), verb, json, body)
}

/// Run `body` on a fresh connection to the server `spec` names, local or
/// `--remote`.
fn run_on_server<F>(spec: ServerSpec, verb: &str, json: bool, body: F) -> ExitCode
where
    F: AsyncFnOnce(&mut Connection) -> Result<ExitCode, Refusal>,
{
    ctx::run(spec, verb, json, |ctx| {
        ctx.rt.block_on(async {
            let mut conn = ctx.connect(verb).await?;
            body(&mut conn).await
        })
    })
}

/// `phux rm TARGET`: remove a resource whose execution has ended, or delete
/// a session with no members. Asks first unless `yes`.
pub(crate) fn run_rm(target: &str, yes: bool, json: bool, socket: Option<PathBuf>) -> ExitCode {
    if let Err(refusal) = crate::commands::targets::parse_target(Some(target)) {
        return refusal.emit(json);
    }
    if let Err(code) = confirm::confirmed_for(json, yes, &format!("remove {target}")) {
        return code;
    }
    run_on(socket, "rm", json, async |conn| {
        let inventory = records(conn, "rm").await?;
        let resolved = resolve(conn, &inventory, target, "rm").await?;
        let (result, key, line) = match &resolved {
            Target::Session(record) => (
                org::delete_session(conn, record.key).await,
                key_text(&inventory, *record.key.as_bytes()),
                format!("deleted session {}", quoted(&record.name)),
            ),
            Target::Resource(record) => (
                org::remove_resource(conn, record.key).await,
                key_text(&inventory, *record.key.as_bytes()),
                format!("removed {target}"),
            ),
        };
        finish(json, "rm", target, &key, result, &line)
    })
}

/// `phux project link SESSION NAME` (`project: Some`) and `phux project
/// unlink SESSION` (`None`): set or clear the session's project link on the
/// server that owns it (`SESSION_SET_PROJECT`, last writer wins). Every
/// client groups sessions across hosts by that link. The name is trimmed
/// first. Exit 0 success, 1 no server or no such session, 2 refusal or a
/// server without `SESSION_PROJECT`.
pub(crate) fn run_set_project(
    target: &str,
    project: Option<&str>,
    json: bool,
    server: ServerSpec,
) -> ExitCode {
    let project = project.map(str::trim);
    let verb = if project.is_some() {
        "project link"
    } else {
        "project unlink"
    };
    run_on_server(server, verb, json, async |conn| {
        let inventory = records(conn, verb).await?;
        let record = match resolve(conn, &inventory, target, verb).await? {
            Target::Session(record) => record,
            Target::Resource(_) => {
                return Err(Refusal::new(
                    codes::WRONG_RESOURCE_KIND,
                    format!("{verb}: {target} is a pane; a project link names a session"),
                    "name the session (`phux ls` lists them)",
                    1,
                ));
            }
        };
        let key = key_text(&inventory, *record.key.as_bytes());
        let committed = org::set_session_project(conn, record.key, project)
            .await
            .map_err(|err| Refusal::org(verb, &err))?;
        if json {
            let mut document = committed_document(verb, target, &key, &committed);
            document["session"] = serde_json::json!(record.name);
            document["project"] = serde_json::json!(project);
            return Ok(crate::output::json(&document));
        }
        match project {
            Some(project) => outln!(
                "linked session {} to project {}",
                quoted(&record.name),
                quoted(project)
            ),
            None => outln!("unlinked session {} from its project", quoted(&record.name)),
        }
        Ok(ExitCode::SUCCESS)
    })
}

/// `phux relaunch TARGET`: start a new run of a stopped resource.
pub(crate) fn run_relaunch(
    target: &str,
    approve_raw: bool,
    json: bool,
    socket: Option<PathBuf>,
) -> ExitCode {
    run_on(socket, "relaunch", json, async |conn| {
        let inventory = records(conn, "relaunch").await?;
        let record = match resolve(conn, &inventory, target, "relaunch").await? {
            Target::Resource(record) => record,
            Target::Session(record) => {
                return Err(Refusal::new(
                    codes::WRONG_RESOURCE_KIND,
                    format!(
                        "relaunch: {target} is session {}; relaunch takes a pane",
                        crate::output::quoted(&record.name)
                    ),
                    format!(
                        "relaunch every pane a restart ended with `phux restore {}`",
                        record.name
                    ),
                    1,
                ));
            }
        };
        let key = key_text(&inventory, *record.key.as_bytes());
        if approve_raw {
            return raw_relaunch::run(conn, &record, target, json).await;
        }
        let result = org::relaunch(conn, record.key).await;
        let line = result
            .as_ref()
            .ok()
            .and_then(|committed| committed.target.as_ref())
            .map_or_else(
                || format!("relaunched {target}"),
                |live| {
                    format!(
                        "relaunched {target} as {}",
                        phux_client::selector::format_terminal_id(&live.resource)
                    )
                },
            );
        finish(json, "relaunch", target, &key, result, &line)
    })
}

/// Print one edit's result: the line (or `--json` document) on success, the
/// failure on error.
fn finish(
    json: bool,
    verb: &str,
    target: &str,
    key: &str,
    result: Result<Committed, OrgError>,
    line: &str,
) -> Result<ExitCode, Refusal> {
    match result {
        Ok(committed) if json => {
            return Ok(crate::output::json(&committed_document(
                verb, target, key, &committed,
            )));
        }
        Ok(_) => outln!("{line}"),
        Err(err) => return Err(raw_relaunch::refusal(verb, target, &err)),
    }
    Ok(ExitCode::SUCCESS)
}

/// What `phux restore` relaunches ([`OrgInventory::restorable`]).
fn restore_targets(inventory: &OrgInventory, session: Option<&SessionKey>) -> Vec<ResourceKey> {
    inventory
        .restorable(session)
        .into_iter()
        .map(|record| record.key)
        .collect()
}

/// `phux restore [SESSION]`: relaunch every resource a server restart ended
/// and every Terminal never started ([`restore_targets`]): one summary line,
/// plus one per refusal (`verbose`: one per resource). Exit 0 when every
/// relaunch committed (or there was nothing to relaunch), 2 when any was
/// refused.
pub(crate) fn run_restore(
    session: Option<&str>,
    verbose: bool,
    dry_run: bool,
    json: bool,
    socket: Option<PathBuf>,
) -> ExitCode {
    run_on(socket, "restore", json, async |conn| {
        let inventory = records(conn, "restore").await?;
        let key =
            match session {
                None => None,
                Some(name) => Some(inventory.session_named(name).map(|r| r.key).ok_or_else(
                    || {
                        Refusal::new(
                            codes::NO_SUCH_TARGET,
                            format!("no such session: {name}"),
                            "run `phux ls` to see sessions",
                            1,
                        )
                    },
                )?),
            };
        let targets = restore_targets(&inventory, key.as_ref());
        if dry_run {
            let plan = restore_report::fetch_plan(conn).await;
            let resumes = super::program_resume::fetch(conn).await;
            return Ok(restore_report::render_dry_run(
                &KeyNames::of_inventory(&inventory),
                &targets,
                &plan,
                &resumes,
                json,
            ));
        }
        let mut results = Vec::new();
        for target in targets {
            let result = org::relaunch(conn, target).await;
            results.push((target, result));
        }
        let names = KeyNames::of_inventory(&inventory);
        if json {
            return Ok(restore_report::restore_document(&names, &results));
        }
        Ok(restore_report::render_restore(
            &names, &results, session, verbose,
        ))
    })
}

/// What `phux mv`'s destination names.
pub(crate) enum MoveDest {
    /// A session: a membership move ([`run_move_into_session`]).
    Session,
    /// Anything else: a placement beside a pane.
    Pane,
}

/// Whether `dest` names a session `phux mv` moves into, rather than a pane
/// to place beside. A server without `ORGANIZATION` has no membership move,
/// so every destination is a pane there.
pub(crate) fn classify_dest(dest: &str, socket: Option<&std::path::Path>) -> MoveDest {
    let Ok(parsed) = selector::parse(dest) else {
        return MoveDest::Pane;
    };
    if !matches!(parsed, Selector::Session(_) | Selector::Key(_)) {
        return MoveDest::Pane;
    }
    let socket_path = socket.map_or_else(phux_config::socket::default_socket_path, PathBuf::from);
    let Ok(rt) = crate::commands::cli_runtime() else {
        return MoveDest::Pane;
    };
    rt.block_on(async {
        let Ok(mut conn) = Connection::connect(&socket_path).await else {
            return MoveDest::Pane;
        };
        let Ok(inventory) = org::fetch(&mut conn, OrgFilter::All, 1).await else {
            return MoveDest::Pane;
        };
        let names_session = match &parsed {
            Selector::Session(name) => inventory.session_named(name).is_some(),
            Selector::Key(prefix) => matches!(
                inventory.resolve_key_prefix(prefix),
                Ok(KeyMatch::Session(_))
            ),
            _ => false,
        };
        if names_session {
            MoveDest::Session
        } else {
            MoveDest::Pane
        }
    })
}

/// `phux mv SOURCE SESSION`: make SOURCE a member of SESSION. Membership
/// only: its process survives and it is not placed in SESSION's layout.
pub(crate) fn run_move_into_session(
    source: &str,
    dest: &str,
    json: bool,
    socket: Option<PathBuf>,
) -> ExitCode {
    run_on(socket, "mv", json, async |conn| {
        let inventory = records(conn, "mv").await?;
        let to: SessionKey = match resolve(conn, &inventory, dest, "mv").await? {
            Target::Session(record) => record.key,
            Target::Resource(_) => {
                return Err(Refusal::new(
                    codes::NO_SUCH_TARGET,
                    format!("mv: {dest} is not a session"),
                    "name the destination session, or a pane to place beside",
                    1,
                ));
            }
        };
        let record = match resolve(conn, &inventory, source, "mv").await? {
            Target::Resource(record) => record,
            Target::Session(record) => {
                return Err(Refusal::new(
                    codes::WRONG_RESOURCE_KIND,
                    format!(
                        "mv: {source} is session {}; mv moves a pane",
                        crate::output::quoted(&record.name)
                    ),
                    "name one pane (`@N`, `name:N.M`, or a key `^ab23cd`)",
                    1,
                ));
            }
        };
        let key = key_text(&inventory, *record.key.as_bytes());
        let result = org::move_resource(conn, record.key, to).await;
        let line = format!("moved {key} into session {}", quoted(dest));
        finish(json, "mv", source, &key, result, &line)
    })
}

/// Whether `target` names a pane, so `phux rename` labels a resource rather
/// than renaming a session: any selector but a bare session name.
pub(crate) fn names_resource(target: &str) -> bool {
    !matches!(selector::parse(target), Ok(Selector::Session(_)) | Err(_))
}

/// `phux rename PANE NEW_NAME`: set a resource's label.
pub(crate) fn run_rename_resource(
    target: &str,
    new_name: &str,
    json: bool,
    server: ServerSpec,
) -> ExitCode {
    ctx::run(server, "rename", json, |ctx| {
        ctx.rt.block_on(async {
            let mut conn = ctx.connect("rename").await?;
            let inventory = records(&mut conn, "rename").await?;
            let record = match resolve(&mut conn, &inventory, target, "rename").await? {
                Target::Resource(record) => record,
                Target::Session(record) => {
                    // A key prefix can name a session: rename it as one.
                    drop(conn);
                    let session = &record.name;
                    return crate::commands::rename::rename_session(
                        &ctx.target,
                        session,
                        new_name,
                        json,
                    )
                    .await;
                }
            };
            let key = key_text(&inventory, *record.key.as_bytes());
            let result = org::rename_resource(&mut conn, record.key, Some(new_name)).await;
            drop(conn);
            finish(
                json,
                "rename",
                target,
                &key,
                result,
                &format!("renamed {key} to {}", quoted(new_name)),
            )
        })
    })
}

#[cfg(test)]
mod tests;
