//! `phux forward ls` and `phux forward close ID`: the server's forward
//! listener registry, from any client (`docs/ssh.md#forwarding-a-port`).

use std::path::PathBuf;
use std::process::ExitCode;

use phux_client::attach::connection::Connection;
use phux_protocol::caps::ServerFeatureExt2;
use phux_protocol::forward::{ForwardDirection, ForwardListener, ForwardOp};
use phux_protocol::wire::frame::{Command, CommandResult, CommandValue, ErrorCode};

use crate::commands::ctx::{self, Ctx};
use crate::commands::json_err::{Refusal, codes};
use crate::commands::{ForwardAction, RemoteOpt};
use crate::exit_codes::EXIT_FAILURE;

/// Run `ls` or `close` against their own `--remote`, else `parent`'s (the
/// one before the verb).
pub(crate) fn run(action: ForwardAction, parent: RemoteOpt, socket: Option<PathBuf>) -> ExitCode {
    let pick = |own: RemoteOpt| RemoteOpt {
        remote: own.remote.or(parent.remote),
    };
    match action {
        ForwardAction::Ls { json, remote } => {
            ctx::run(pick(remote).with_socket(socket), "forward", json, ls)
        }
        ForwardAction::Close { id, json, remote } => {
            let spec = pick(remote).with_socket(socket);
            ctx::run(spec, "forward", json, |ctx| close(ctx, id, json))
        }
    }
}

fn ls(ctx: &Ctx) -> Result<ExitCode, Refusal> {
    let listeners = match ask(ctx, ForwardOp::List)? {
        Some(CommandValue::ForwardListeners(listeners)) => listeners,
        Some(other) => return Err(unexpected(&crate::replies::value_kind(&other))),
        None => return Err(unexpected("a bare OK")),
    };
    if ctx.json {
        return Ok(crate::output::json(&listed_json(&listeners)));
    }
    print_table(&listeners);
    Ok(ExitCode::SUCCESS)
}

pub(super) fn listed_json(listeners: &[ForwardListener]) -> serde_json::Value {
    let listeners: Vec<_> = listeners.iter().map(listener_json).collect();
    serde_json::json!({
        "schema_version": 1,
        "operation": "forward_ls",
        "listeners": listeners,
    })
}

pub(super) fn closed_json(id: u64) -> serde_json::Value {
    serde_json::json!({ "schema_version": 1, "closed": id })
}

fn close(ctx: &Ctx, id: u64, json: bool) -> Result<ExitCode, Refusal> {
    ask(ctx, ForwardOp::Stop { listener: id })?;
    if json {
        return Ok(crate::output::json(&closed_json(id)));
    }
    outln!("Closed forward listener {id}");
    Ok(ExitCode::SUCCESS)
}

/// Send `op` and return the value it answered with, `None` for a bare `OK`.
fn ask(ctx: &Ctx, op: ForwardOp) -> Result<Option<CommandValue>, Refusal> {
    ctx.rt.block_on(async {
        let unreachable = |err| ctx.unreachable(&err, "forward");
        let mut conn = ctx.target.connect().await.map_err(unreachable)?;
        supported(&conn)?;
        let reply = conn
            .request(1, Command::Forward { op })
            .await
            .map_err(unreachable)?;
        match reply.into_parts().0 {
            CommandResult::OkWith(value) => Ok(Some(value)),
            CommandResult::Ok => Ok(None),
            CommandResult::Error { code, message } => Err(refused(code, message)),
            other => Err(unexpected(&crate::replies::kind(&other))),
        }
    })
}

/// An older server, or one with `[forward] tcp = false`, keeps no registry.
fn supported(conn: &Connection) -> Result<(), Refusal> {
    if conn
        .server_features_ext2()
        .contains(ServerFeatureExt2::ForwardRegistry)
    {
        return Ok(());
    }
    Err(Refusal::new(
        codes::SERVER_TOO_OLD,
        "this server keeps no forward registry",
        "upgrade phux on that host, or set `[forward] tcp = true` in its config",
        EXIT_FAILURE,
    ))
}

fn refused(code: ErrorCode, message: String) -> Refusal {
    let kind = if code == ErrorCode::NotFound {
        codes::NO_SUCH_TARGET
    } else {
        codes::TRANSPORT
    };
    Refusal::new(kind, message, "", EXIT_FAILURE)
}

/// The server answered with `kind` (a [`crate::replies`] phrase), not
/// what the verb asked for.
fn unexpected(kind: &str) -> Refusal {
    Refusal::new(
        codes::TRANSPORT,
        format!("the server sent an unexpected answer: {kind}"),
        "",
        EXIT_FAILURE,
    )
}

/// `-L` or `-R`, as the user typed the forward.
const fn flag(direction: ForwardDirection) -> &'static str {
    match direction {
        ForwardDirection::Local => "-L",
        ForwardDirection::Remote => "-R",
    }
}

fn since(ms: u64) -> String {
    i64::try_from(ms)
        .ok()
        .and_then(|ms| jiff::Timestamp::from_millisecond(ms).ok())
        .map_or_else(
            || "?".to_owned(),
            |at| at.strftime("%Y-%m-%d %H:%M:%S").to_string(),
        )
}

pub(super) fn print_table(listeners: &[ForwardListener]) {
    if listeners.is_empty() {
        outln!("No forward listeners on this server.");
        return;
    }
    outln!(
        "{:<5}  {:<3}  {:<22}  {:<22}  {:<24}  {:<19}  {:>4}  {:>10}  {:>10}",
        "ID",
        "FWD",
        "LISTENS ON",
        "REACHES",
        "CLIENT",
        "SINCE (UTC)",
        "OPEN",
        "BYTES IN",
        "BYTES OUT"
    );
    for listener in listeners {
        let row = Row::of(listener);
        outln!(
            "{:<5}  {:<3}  {:<22}  {:<22}  {:<24}  {:<19}  {:>4}  {:>10}  {:>10}",
            listener.id,
            flag(listener.direction),
            row.listen,
            row.target,
            row.client,
            since(listener.since_ms),
            row.open,
            row.inbound,
            row.outbound
        );
    }
}

/// One listener's cells: where each side is, and what the server saw.
struct Row {
    listen: String,
    target: String,
    client: String,
    open: String,
    inbound: String,
    outbound: String,
}

impl Row {
    fn of(listener: &ForwardListener) -> Self {
        let spec = &listener.spec;
        let listen = label(&spec.listen_host, spec.listen_port);
        let target = label(&spec.host, spec.port);
        // Which machine each address is on: a `-R` listens on the server and
        // reaches the client's machine; a `-L` the other way round.
        let (listen, target) = match listener.direction {
            ForwardDirection::Remote => (format!("server {listen}"), format!("client {target}")),
            ForwardDirection::Local => (format!("client {listen}"), format!("server {target}")),
        };
        let name = if listener.client_name.is_empty() {
            "?"
        } else {
            &listener.client_name
        };
        let (open, inbound, outbound) = listener.traffic.map_or_else(
            || ("-".to_owned(), "-".to_owned(), "-".to_owned()),
            |traffic| {
                (
                    traffic.active.to_string(),
                    traffic.to_target.to_string(),
                    traffic.from_target.to_string(),
                )
            },
        );
        Self {
            listen,
            target,
            client: format!("{name} #{}", listener.client_id),
            open,
            inbound,
            outbound,
        }
    }
}

fn label(host: &str, port: u16) -> String {
    phux_client_runtime::control::forward::target_label(host, port)
}

fn listener_json(listener: &ForwardListener) -> serde_json::Value {
    let spec = &listener.spec;
    let traffic = listener.traffic;
    serde_json::json!({
        "id": listener.id,
        "direction": listener.direction.name(),
        "client_id": listener.client_id,
        "client_name": listener.client_name,
        "listen_host": spec.listen_host,
        "listen_port": spec.listen_port,
        "host": spec.host,
        "port": spec.port,
        "since_ms": listener.since_ms,
        "active": traffic.map(|t| t.active),
        "to_target": traffic.map(|t| t.to_target),
        "from_target": traffic.map(|t| t.from_target),
    })
}

#[cfg(test)]
mod tests {
    use phux_protocol::forward::{ForwardSpec, ForwardTraffic};

    use super::*;

    fn listener(direction: ForwardDirection, traffic: Option<ForwardTraffic>) -> ForwardListener {
        ForwardListener {
            id: 3,
            direction,
            client_id: 7,
            client_name: "phux-forward".to_owned(),
            spec: ForwardSpec {
                listen_host: "::1".to_owned(),
                listen_port: 8080,
                host: "localhost".to_owned(),
                port: 3000,
            },
            since_ms: 0,
            traffic,
        }
    }

    /// An answer of the wrong kind is named in words, not dumped as `Debug`.
    #[test]
    fn an_unexpected_answer_says_what_kind_it_was() {
        let reply = CommandResult::OkWith(CommandValue::ForwardOpened(4));
        let refusal = unexpected(&crate::replies::kind(&reply));
        assert_eq!(
            refusal.err.message,
            "the server sent an unexpected answer: a forward id value"
        );
    }

    #[test]
    fn a_row_says_which_machine_each_side_is_on() {
        let traffic = ForwardTraffic {
            active: 2,
            to_target: 10,
            from_target: 2048,
        };
        let remote = Row::of(&listener(ForwardDirection::Remote, Some(traffic)));
        assert_eq!(remote.listen, "server [::1]:8080");
        assert_eq!(remote.target, "client localhost:3000");
        assert_eq!(remote.client, "phux-forward #7");
        assert_eq!(remote.open, "2");
        let local = Row::of(&listener(ForwardDirection::Local, None));
        assert_eq!(local.listen, "client [::1]:8080");
        assert_eq!(local.target, "server localhost:3000");
        assert_eq!((local.open.as_str(), local.inbound.as_str()), ("-", "-"));
    }

    #[test]
    fn json_names_every_field_and_leaves_unknown_traffic_null() {
        let local = listener_json(&listener(ForwardDirection::Local, None));
        assert_eq!(local["direction"], "local");
        assert_eq!(local["listen_port"], 8080);
        assert!(local["active"].is_null() && local["to_target"].is_null());
        let traffic = ForwardTraffic {
            active: 1,
            to_target: 4,
            from_target: 5,
        };
        let remote = listener_json(&listener(ForwardDirection::Remote, Some(traffic)));
        assert_eq!(remote["direction"], "remote");
        assert_eq!(
            (remote["active"].clone(), remote["from_target"].clone()),
            (1.into(), 5.into())
        );
        assert_eq!(since(0), "1970-01-01 00:00:00");
    }
}
