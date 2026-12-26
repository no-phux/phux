//! `phux cp`: copy one file between hosts by composing `GET_FILE` and `PUT_FILE`.
use std::path::Path;
use std::process::ExitCode;
use std::time::Instant;

use phux_client::copy::{CopyError, CopyReceipt, CopyRequest};
use phux_client::selector;
use phux_protocol::ids::{ResourceId, ResourceKind};
use phux_protocol::wire::frame::ResourceLifecycle;
use phux_protocol::wire::info::SessionSnapshot;

use super::attach::far::{self, Far, Takes};
use super::json_err::{self, codes};
use super::server_target::{ServerSpec, ServerTarget};

/// The sentence a destination with no live terminal produces.
fn no_terminal(host: &str) -> String {
    format!("no live terminal on {host}; open one or pass --pane")
}

/// Run `phux cp` as parsed.
pub(crate) fn run(args: crate::commands::CpArgs, socket: Option<std::path::PathBuf>) -> ExitCode {
    let start = Instant::now();
    let crate::commands::CpArgs {
        src,
        dst,
        pane,
        timeout,
        json,
        remote,
    } = args;
    let (source_host, source_path) = match parse_source(&src) {
        Ok(parsed) => parsed,
        Err(message) => return fail(json, codes::USAGE_ERROR, message, 2),
    };
    let dst_host = match parse_dest(&dst) {
        Ok(host) => host,
        Err(message) => return fail(json, codes::USAGE_ERROR, message, 2),
    };
    let own = socket.is_none() && remote.remote.is_none();
    let added = |text: &str, takes: Takes| {
        if !own {
            return Ok(None);
        }
        let way = far::split_path(text)?;
        way.map(|(computer, _)| Far::open(computer, takes, far::Ends::OnEvery))
            .transpose()
    };
    // The destination first: a pane that is not there is asked of it.
    let ways = added(&dst, Takes::Targets).and_then(|to| Ok((to, added(&src, Takes::Nothing)?)));
    let (to, from) = match ways {
        Ok(ways) => ways,
        Err(refusal) => return refusal.emit(json),
    };
    let there = |far: &Far| ServerTarget::local(far.socket());
    let named = source_host.clone();
    let source_host = source_host.filter(|_| from.is_none());
    let pane = pane.map(|pane| match far::halves(&pane) {
        Some((computer, plain)) if to.is_some() && computer == dst_host => plain,
        _ => pane,
    });
    // This computer's server is asked only when one of the two needs it.
    let spec = match (&from, &to) {
        (Some(from), Some(_)) => ServerSpec::local(Some(from.socket().to_path_buf())),
        _ => remote.with_socket(socket),
    };
    let deadline = start + timeout.get();
    let (rt, server, budget) = match spec.prepare_transfer(
        "cp",
        json,
        deadline,
        "copy deadline elapsed during server resolution; nothing copied",
        |message| fail(json, codes::TRANSPORT, message, 1),
    ) {
        Ok(prepared) => prepared,
        Err(code) => return code,
    };
    let extension = phux_client::upload::infer_extension(Path::new(&source_path));
    let status = rt.block_on(async {
        let deadline = tokio::time::Instant::now() + budget;
        let taker = to.as_ref().map(there);
        let source = from.as_ref().map(there);
        let source = source.as_ref().unwrap_or(&server);
        let host = to.is_none().then_some(dst_host.as_str());
        let asked = taker.as_ref().unwrap_or(&server);
        let terminal_id = match resolve_terminal(asked, host, pane.as_deref(), json).await {
            Ok(id) => id,
            Err(code) => return code,
        };
        let request = CopyRequest {
            source_host: source_host.clone(),
            source_path: source_path.clone(),
            terminal_id,
            extension,
        };
        // One connection does when both are this server or its links.
        let to = if from.is_some() || to.is_some() {
            Some(asked.dial())
        } else {
            None
        };
        match phux_client::copy::copy_on(source.dial(), to, request, deadline).await {
            Ok(receipt) => print_receipt(&src, &dst_host, &receipt, json),
            Err(CopyError::Transport(err)) => source.report_unreachable(json, &err, "cp"),
            Err(CopyError::Destination(err)) => asked.report_unreachable(json, &err, "cp"),
            Err(CopyError::Refused { message, .. }) if !json => {
                let (what, next) =
                    super::download::refusal_words(&source_path, named.as_deref(), &message);
                json_err::Refusal::new(codes::TRANSPORT, what, next, 1).emit(false)
            }
            Err(CopyError::Refused { message, .. }) => fail(json, codes::TRANSPORT, &message, 1),
            Err(CopyError::Deadline) => fail(json, codes::TIMEOUT, "copy deadline elapsed", 1),
        }
    });
    rt.shutdown_background();
    status
}

/// `HOST:/abs/path` names a satellite; a bare absolute path reads the server
/// itself. The split is only taken when the prefix contains no `/`.
pub(super) fn parse_source(source: &str) -> Result<(Option<String>, String), &'static str> {
    match split_host(source) {
        Some((host, path)) if path.starts_with('/') => Ok((Some(host), path.to_owned())),
        None if source.starts_with('/') => Ok((None, source.to_owned())),
        Some(_) | None => Err("SOURCE must be an absolute path, as PATH or HOST:PATH"),
    }
}

/// `HOST:` names the destination. The server chooses the path.
pub(super) fn parse_dest(dest: &str) -> Result<String, &'static str> {
    match split_host(dest) {
        Some((host, "")) => Ok(host),
        _ => Err("DEST must be HOST: with no path; the server chooses where the file lands"),
    }
}

fn split_host(spec: &str) -> Option<(String, &str)> {
    let (host, path) = spec.split_once(':')?;
    if host.is_empty() || host.contains('/') {
        return None;
    }
    Some((host.to_owned(), path))
}

/// A live terminal on `host`, or on `server` itself without one.
async fn resolve_terminal(
    server: &ServerTarget,
    host: Option<&str>,
    pane: Option<&str>,
    json: bool,
) -> Result<ResourceId, ExitCode> {
    let mut conn = server
        .connect()
        .await
        .map_err(|err| server.report_unreachable(json, &err, "cp"))?;
    let hub = match phux_client::whoami::fetch_on(&mut conn).await {
        Ok(fetched) => fetched.record.host,
        Err(phux_client::whoami::WhoamiError::Transport(err)) => {
            return Err(server.report_unreachable(json, &err, "cp"));
        }
        Err(err) => return Err(json_err::emit(json, &err.refusal(), 1)),
    };
    let host = host.unwrap_or(&hub);
    let view = phux_client::state::get_state_on(&mut conn)
        .await
        .map_err(|err| server.report_unreachable(json, &err, "cp"))?;
    let id = if let Some(raw) = pane {
        named_terminal(&mut conn, &view, raw, host, &hub, json).await?
    } else if !host_is_known(view.snapshot(), host, &hub) {
        return Err(fail(
            json,
            codes::NO_SUCH_TARGET,
            &format!("unknown host {host}"),
            1,
        ));
    } else {
        any_live(view.snapshot(), host, &hub)
            .ok_or_else(|| fail(json, codes::NO_SUCH_TARGET, &no_terminal(host), 1))?
    };
    drop(conn);
    Ok(id)
}

async fn named_terminal(
    conn: &mut phux_client::attach::connection::Connection,
    view: &phux_client::state::StateView,
    raw: &str,
    host: &str,
    hub: &str,
    json: bool,
) -> Result<ResourceId, ExitCode> {
    let selector = selector::parse(raw).map_err(|err| {
        json_err::Refusal::new(
            codes::INVALID_SELECTOR,
            err.to_string(),
            "use a pane selector",
            2,
        )
        .emit(json)
    })?;
    let candidates = phux_client::state::resolve_targets_on(conn, &selector, view.snapshot())
        .await
        .map_err(|err| super::report_agent_resolve_error(json, &err, true))?;
    let resolved = super::upload::pick_upload_terminal(view, &selector, &candidates, raw, json)?;
    if !on_host(&resolved.id, host, hub, view.snapshot()) {
        return Err(fail(
            json,
            codes::NO_SUCH_TARGET,
            &format!(
                "pane {} is not on {host}",
                selector::format_terminal_id(&resolved.id)
            ),
            1,
        ));
    }
    Ok(resolved.id)
}

fn any_live(snapshot: &SessionSnapshot, host: &str, hub: &str) -> Option<ResourceId> {
    snapshot
        .resources
        .iter()
        .find(|info| is_live(info.kind, info.lifecycle) && on_host(&info.id, host, hub, snapshot))
        .map(|info| info.id.clone())
}

fn host_is_known(snapshot: &SessionSnapshot, host: &str, hub: &str) -> bool {
    host == hub || snapshot.hosts().iter().any(|row| row.host.as_str() == host)
}

fn is_live(kind: ResourceKind, lifecycle: ResourceLifecycle) -> bool {
    kind == ResourceKind::Terminal
        && matches!(
            lifecycle,
            ResourceLifecycle::Running | ResourceLifecycle::Frozen
        )
}

/// A satellite name selects that satellite. Any other name that equals the
/// serving host selects the hub's own terminals.
fn on_host(id: &ResourceId, host: &str, hub: &str, snapshot: &SessionSnapshot) -> bool {
    let satellite = snapshot.hosts().iter().any(|row| row.host.as_str() == host);
    if satellite {
        return id.host().is_some_and(|name| name.as_str() == host);
    }
    host == hub && id.is_local()
}

pub(super) fn print_receipt(
    src: &str,
    dst_host: &str,
    receipt: &CopyReceipt,
    json: bool,
) -> ExitCode {
    if json {
        outln!(
            "{}",
            serde_json::json!({
                "src": src,
                "dst_host": dst_host,
                "dst_path": receipt.path,
                "bytes": receipt.bytes,
                "sha256": phux_client::copy::sha256_hex(&receipt.sha256),
            })
        );
    } else {
        outln!("{}", receipt.path);
    }
    ExitCode::SUCCESS
}

fn fail(json: bool, code: &'static str, message: &str, status: u8) -> ExitCode {
    json_err::Refusal::new(
        code,
        message,
        "check the source, the destination host, and that a terminal is open there",
        status,
    )
    .emit(json)
}

#[cfg(test)]
mod tests {
    use super::{no_terminal, parse_dest, parse_source};

    #[test]
    fn source_and_dest_keep_an_absolute_path_on_its_host() {
        assert_eq!(
            parse_source("/etc/hostname").unwrap(),
            (None, "/etc/hostname".to_owned())
        );
        assert_eq!(
            parse_source("mini:/etc/hostname").unwrap(),
            (Some("mini".to_owned()), "/etc/hostname".to_owned())
        );
        assert!(parse_source("mini:relative").is_err());
        assert!(parse_source("relative").is_err());
        assert_eq!(parse_dest("box:").unwrap(), "box");
        assert!(parse_dest("box:/tmp/out").is_err());
        assert!(parse_dest("/tmp/out").is_err());
        assert_eq!(
            no_terminal("box"),
            "no live terminal on box; open one or pass --pane"
        );
    }
}
