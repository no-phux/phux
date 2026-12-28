//! What `status`, `version` and `whoami` say of the server.

use std::path::Path;
use std::process::ExitCode;

use phux_client::blocks::{Asker, LinkError};
use phux_protocol::Version;
use phux_protocol::v2::VERSION;
use phux_protocol::v2::host::{AWAKE, LISTENERS};
use phux_protocol::wire::RemoteListenersReport;
use serde_json::{Value, json};

use super::aim::SessionLine;
use super::ls::in_order;
use super::{Done, Server, old};
use crate::commands::status::{keep_awake_value, remote_value};
use crate::commands::update::handoff::command_at;
use crate::commands::{StatusArgs, VersionArgs, WhoamiArgs};
use crate::human::{Table, key_values, name_cell};

/// Printed for what there is none of.
const NONE: &str = "none";

fn version_json(version: Version) -> Value {
    json!({ "major": version.major, "minor": version.minor, "patch": version.patch })
}

/// A server's version, and that of this phux where it is another.
fn beside_ours(theirs: &str, socket: &Path) -> String {
    let ours = phux_config::build_name::label();
    if theirs == ours {
        return ours.to_owned();
    }
    let upgrade = command_at(socket);
    format!("{theirs} (this client: {ours}); `{upgrade}` takes it along")
}

fn dotted(version: Version) -> String {
    format!("{}.{}.{}", version.major, version.minor, version.patch)
}

/// Which phux was asked, for a person who asks while no server answers.
pub(super) fn client_version() {
    if crate::json_output_requested() {
        return;
    }
    let client = phux_config::build_name::label().to_owned();
    for line in key_values(&[
        ("Client version", client),
        ("Client protocol", dotted(VERSION)),
    ]) {
        outln!("{line}");
    }
}

pub(super) fn version(server: &Server, _: &VersionArgs) -> ExitCode {
    let client = phux_config::build_name::label();
    let (version, protocol) = (server.link.version(), server.link.protocol());
    if server.json {
        return crate::output::json(&json!({
            "schema_version": 1,
            "client": { "version": client, "protocol": version_json(VERSION) },
            "server": { "version": version, "protocol": version_json(protocol) },
        }));
    }
    let lines = key_values(&[
        ("Client version", client.to_owned()),
        ("Client protocol", dotted(VERSION)),
        ("Server version", version.to_owned()),
        ("Server protocol", dotted(protocol)),
    ]);
    for line in lines {
        outln!("{line}");
    }
    ExitCode::SUCCESS
}

pub(super) async fn status(mut server: Server, _: StatusArgs) -> Done {
    let problem = pane_problem(&server);
    let host = server.host().await?;
    let awake = server.link.read_host(AWAKE, &json!({})).await?;
    let remote = server.listeners().await?;
    let here = in_order(&host)?;
    // This one is only asking.
    let clients: Vec<_> = host
        .clients
        .iter()
        .filter(|one| one.session.is_some())
        .collect();
    let shown_by = |key| {
        clients
            .iter()
            .filter(|one| one.session == Some(key))
            .count()
    };
    if server.json {
        let sessions: Vec<_> = here
            .iter()
            .map(|line| {
                json!({
                    "name": line.session.name,
                    "windows": line.session.tabs.len(),
                    "blocks": line.blocks,
                    "attached_clients": shown_by(line.session.key),
                })
            })
            .collect();
        return Ok(crate::output::json(&json!({
            "schema_version": 1,
            "running": true,
            "pid": server.link.server_pid(),
            "socket": server.socket.display().to_string(),
            "host": host.name,
            "protocol": version_json(server.link.protocol()),
            "client_protocol": version_json(VERSION),
            "server_version": server.link.version(),
            "client_version": phux_config::build_name::label(),
            "clients": clients.len(),
            "sessions": sessions,
            "keep_awake": awake,
            "remote_listeners": remote.map_or_default(|report| report.listeners),
            "old_server": old::document(&server.socket),
            "came_along": old::came(&server.socket),
            "pane_problem": problem,
        })));
    }
    // The intake is there before anyone made a session.
    let made = |line: &&SessionLine| line.session.key != host.intake || line.blocks > 0;
    let here: Vec<_> = here.iter().filter(made).collect();
    let pid = server.link.server_pid();
    let mut fields = vec![
        (
            "Server",
            pid.map_or_else(
                || "running".to_owned(),
                |pid| format!("running (pid {pid})"),
            ),
        ),
        ("Host", host.name.clone()),
        ("Socket", server.socket.display().to_string()),
        ("Protocol", dotted(server.link.protocol())),
        (
            "Version",
            beside_ours(server.link.version(), &server.socket),
        ),
        ("Remote", remote_value(remote.as_ref())),
        ("Clients", format!("{} attached", clients.len())),
        ("Sessions", here.len().to_string()),
    ];
    if !awake.is_null() {
        fields.push(("Keep awake", keep_awake_value(&awake)));
    }
    let log = phux_config::instance::server_log_path();
    fields.push(("Log", log.display().to_string()));
    if let Some(problem) = problem {
        fields.push(("Pane", problem));
    }
    for line in key_values(&fields) {
        outln!("{line}");
    }
    outln!("");
    let mut table = Table::new(&["SESSION", "TABS", "BLOCKS", "CLIENTS"]);
    for line in here {
        table.row([
            name_cell(&line.session.name),
            line.session.tabs.len().to_string(),
            line.blocks.to_string(),
            shown_by(line.session.key).to_string(),
        ]);
    }
    table.print();
    old::say(&server.socket);
    Ok(ExitCode::SUCCESS)
}

impl Server {
    /// Where it is reached from elsewhere. `None` when it does not say: it may be
    /// from before it could.
    async fn listeners(&mut self) -> Result<Option<RemoteListenersReport>, LinkError> {
        let report = match self.link.read_host(LISTENERS, &json!({})).await {
            Err(LinkError::Refused(_)) => return Ok(None),
            report => report?,
        };
        serde_json::from_value(report).map_err(|why| LinkError::Nonsense(why.to_string()))
    }
}

/// Why this is not in the pane that its environment names, so that a hook does
/// not report for it. A caller of whom that is not sure is not disproved.
fn pane_problem(server: &Server) -> Option<String> {
    let own = crate::environment::own_pane_on(&server.socket);
    let doubt = own.doubt().filter(|doubt| doubt.disproved());
    doubt.map(ToString::to_string)
}

/// Who the server takes this caller for: that is what it told it, and not
/// what the environment says.
pub(super) async fn whoami(mut server: Server, _: WhoamiArgs) -> Done {
    let own = server.own_block().await?;
    let host = server.host().await?;
    let signs = matches!(server.link.asker(), Asker::Block { signs: true, .. });
    let (name, credential) = match server.link.asker() {
        Asker::NoBlock { name, credential } => (name.clone(), credential.clone()),
        Asker::Block { .. } | Asker::Unconfirmed => (None, None),
    };
    let doubt = matches!(server.link.asker(), Asker::Unconfirmed)
        .then_some("the server can't tell which program asks");
    let row = match &own {
        Some(own) => Some(server.row(own).await?),
        None => None,
    };
    if server.json {
        let row = serde_json::to_value(&row).map_err(|why| LinkError::Nonsense(why.to_string()))?;
        return Ok(crate::output::json(&json!({
            "schema_version": 1,
            "principal": name,
            "credential_id": credential,
            "host": host.name,
            "server_version": server.link.version(),
            "pane": own.as_ref().map(|own| format!("@{}", own.alias.0)),
            "pane_doubt": doubt,
            "block": row,
            "signs": signs,
        })));
    }
    let pane = own.map(|own| format!("@{}", own.alias.0));
    let lines = key_values(&[
        (
            "Principal",
            name.or(credential).unwrap_or_else(|| NONE.to_owned()),
        ),
        ("Host", host.name.clone()),
        ("Server version", server.link.version().to_owned()),
        (
            "Block",
            pane.unwrap_or_else(|| doubt.unwrap_or(NONE).to_owned()),
        ),
    ]);
    for line in lines {
        outln!("{line}");
    }
    Ok(ExitCode::SUCCESS)
}
