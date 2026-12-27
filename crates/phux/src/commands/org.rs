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
use phux_client::org::{self, CommittedDocument, KeyMatch, KeyNames, OrgError, OrgInventory};
use phux_client::selector::Selector;
use phux_protocol::wire::frame::{OrgFilter, ResourceRecord, SessionRecord};

use crate::commands::ctx;
use crate::commands::json_err::{CliError, Refusal, codes};
use crate::commands::server_target::ServerSpec;
use crate::output::quoted;

/// What a target names.
#[derive(Debug, Clone)]
pub(crate) enum Target {
    /// A session record.
    Session(SessionRecord),
    /// A resource record.
    Resource,
}

mod lock;
mod raw_relaunch;
mod reboot;
mod restore_report;
mod targeting;
pub(crate) use reboot::run_reboot_check;
pub(crate) use targeting::resolve;
use targeting::{key_text, records};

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
            Target::Resource => {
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
            let mut document =
                serde_json::json!(CommittedDocument::new(verb, target, &key, &committed));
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

#[cfg(test)]
mod tests;
