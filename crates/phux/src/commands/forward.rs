//! `phux forward -L`: listen here, carry each connection to a port on the
//! server's loopback (`docs/ssh.md#forwarding-a-port`) through the shared
//! [`LocalForwards`]. Runs until Ctrl-C.
//! `phux forward --agent` is in [`super::forward_agent`].
use std::process::ExitCode;
use std::sync::Arc;

use phux_client_runtime::control::{ControlOptions, Event, Status};
use phux_client_runtime::local_forward::{Failure, LocalForwards, Remote, Stage};
use phux_client_runtime::runtime::{Client, ClientOptions, Listener, Runtime};
use tokio::sync::Notify;

/// One `-L` argument: where to listen here and what to reach there.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Spec {
    bind: String,
    local_port: u16,
    host: String,
    port: u16,
}

/// Parse `[bind_addr:]local_port:remote_host:remote_port`, with an IPv6
/// address in brackets as ssh spells it, or a lone `port`, which is
/// `port:localhost:port`.
fn parse(spec: &str) -> Result<Spec, String> {
    const USAGE: &str = "expected PORT or [BIND_ADDR:]LOCAL_PORT:REMOTE_HOST:REMOTE_PORT";
    let mut parts = Vec::new();
    let mut rest = spec;
    while !rest.is_empty() {
        let (part, tail) = match rest.strip_prefix('[') {
            Some(bracketed) => {
                let (addr, tail) = bracketed.split_once(']').ok_or(USAGE)?;
                (addr, tail)
            }
            None => rest.split_at(rest.find(':').unwrap_or(rest.len())),
        };
        parts.push(part);
        rest = match tail.strip_prefix(':') {
            Some(next) if !next.is_empty() => next,
            None if tail.is_empty() => "",
            _ => return Err(USAGE.to_owned()),
        };
    }
    let port = |text: &str| {
        text.parse::<u16>()
            .map_err(|_| format!("{text:?} is not a port; {USAGE}"))
    };
    let (bind, local_port, host, remote_port) = match parts[..] {
        [both] => ("127.0.0.1", both, "localhost", both),
        [local, host, remote] => ("127.0.0.1", local, host, remote),
        [bind, local, host, remote] => (bind, local, host, remote),
        _ => return Err(USAGE.to_owned()),
    };
    if bind.is_empty() || host.is_empty() {
        return Err(USAGE.to_owned());
    }
    Ok(Spec {
        bind: bind.to_owned(),
        local_port: port(local_port)?,
        host: host.to_owned(),
        port: port(remote_port)?,
    })
}

pub(super) struct Activity(pub(super) Notify);

impl Listener for Activity {
    fn on_activity(&self) {
        self.0.notify_one();
    }
}

/// Every `-L`, or with none `--agent` (`yes` skips its per-signature ask).
pub(crate) fn run(
    args: crate::commands::ForwardArgs,
    socket: Option<std::path::PathBuf>,
) -> ExitCode {
    let spec = args.remote.with_socket(socket);
    let yes = args.yes;
    let mut forwards = Vec::new();
    for local in &args.local {
        match parse(local) {
            Ok(forward) => forwards.push(forward),
            Err(err) => {
                error!("-L {local}: {err}");
                return ExitCode::from(2);
            }
        }
    }
    let host = spec.remote.clone();
    let (rt, server) = match spec.prepare("forward", false) {
        Ok(value) => value,
        Err(code) => return code,
    };
    // One bounded dial first: the runtime below would redial a server that is
    // not there for longer than PHUX_TIMEOUT, and without its exit code.
    if let Err(err) = rt.block_on(server.connect()) {
        return server.report_unreachable(false, &err, "forward");
    }
    let options = ClientOptions {
        control: ControlOptions {
            client_name: "phux-forward".to_owned(),
            attach: None,
            viewport: (0, 0),
            auto_attach_foreign_spawns: false,
            subscribe_agent_sessions: false,
            ..ControlOptions::default()
        },
        ..ClientOptions::default()
    };
    // The runtime reconnects on its own; a forward only has to notice.
    let client = match Runtime::connect(super::upload::managed_target(server.dial()), options) {
        Ok(client) => Arc::new(client),
        Err(err) => {
            error!("{err}");
            return ExitCode::FAILURE;
        }
    };
    let status = rt.block_on(async {
        let activity = Arc::new(Activity(Notify::new()));
        client.set_listener(activity.clone());
        if let Err(code) = attached(&client, &activity).await {
            return code;
        }
        if forwards.is_empty() {
            super::forward_agent::serve(&client, &activity, host, yes).await
        } else {
            serve(&client, &activity, &forwards).await
        }
    });
    client.close();
    rt.shutdown_background();
    status
}

/// Wait for the first connection to be established.
async fn attached(client: &Client, activity: &Activity) -> Result<(), ExitCode> {
    loop {
        let _ = client.take_events();
        match client.status() {
            Status::Attached => return Ok(()),
            status if status.is_terminal() => return Err(unreachable_server(client)),
            _ => activity.0.notified().await,
        }
    }
}

async fn serve(client: &Arc<Client>, activity: &Activity, specs: &[Spec]) -> ExitCode {
    if !client.with_control(|control| control.forward_supported()) {
        error!(
            "the server does not advertise FORWARD_TCP: upgrade phux on that host, or set \
             `[forward] tcp = true` in its config"
        );
        return ExitCode::FAILURE;
    }
    let forwards = match LocalForwards::new(Client::clone(client), Arc::new(report)) {
        Ok(forwards) => forwards,
        Err(err) => {
            error!("cannot start forwarding: {err}");
            return ExitCode::FAILURE;
        }
    };
    // One that is taken fails the run; dropping `forwards` stops the rest.
    for spec in specs {
        let remote = Remote {
            host: spec.host.clone(),
            port: spec.port,
        };
        if let Err(err) = forwards.listen((spec.bind.as_str(), spec.local_port), remote) {
            error!("cannot listen on {}:{}: {err}", spec.bind, spec.local_port);
            return ExitCode::FAILURE;
        }
    }
    for forward in forwards.list() {
        outln!(
            "Forwarding {} to {} on the server; Ctrl-C stops",
            forward.local,
            forward.remote
        );
    }
    until_stopped(client, activity).await
}

/// Report the phux connection's outages until Ctrl-C, or until it is gone
/// for good.
async fn until_stopped(client: &Client, activity: &Activity) -> ExitCode {
    let mut lost = false;
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => return ExitCode::SUCCESS,
            () = activity.0.notified() => {
                for event in client.take_events() {
                    match event {
                        // Once per outage: every failed redial reports again.
                        Event::ConnectionLost { .. } if !lost => {
                            lost = true;
                            warn!("lost the phux connection; open connections were closed, reconnecting");
                        }
                        Event::StatusChanged(Status::Attached) if lost => {
                            lost = false;
                            info!("reconnected");
                        }
                        _ => {}
                    }
                }
                if client.status().is_terminal() {
                    return unreachable_server(client);
                }
            }
        }
    }
}

/// Say why a connection was not carried; a lost phux connection is said
/// once, by [`serve`].
fn report(failure: Failure) {
    let Failure {
        remote,
        stage,
        error,
    } = failure;
    match stage {
        Stage::Accept => warn!("accepting a connection for {remote}: {error}"),
        Stage::Open => warn!("{remote} refused: {error}"),
        Stage::Relay => warn!("{remote}: {error}"),
    }
}

pub(super) fn unreachable_server(client: &Client) -> ExitCode {
    let why = client.last_error().unwrap_or_else(|| "closed".to_owned());
    error!("cannot reach the phux server: {why}");
    ExitCode::FAILURE
}

#[cfg(test)]
mod tests {
    use super::{Spec, parse};

    fn spec(bind: &str, local_port: u16, host: &str, port: u16) -> Spec {
        Spec {
            bind: bind.to_owned(),
            local_port,
            host: host.to_owned(),
            port,
        }
    }

    #[test]
    fn a_forward_names_a_local_port_and_a_remote_host_and_port() {
        assert_eq!(
            parse("3000:localhost:8080"),
            Ok(spec("127.0.0.1", 3000, "localhost", 8080))
        );
        assert_eq!(
            parse("0.0.0.0:3000:127.0.0.1:80"),
            Ok(spec("0.0.0.0", 3000, "127.0.0.1", 80))
        );
        assert_eq!(parse("0:[::1]:80"), Ok(spec("127.0.0.1", 0, "::1", 80)));
        assert_eq!(
            parse("[::1]:3000:db.internal:5432"),
            Ok(spec("::1", 3000, "db.internal", 5432))
        );
        assert_eq!(
            parse("5173"),
            Ok(spec("127.0.0.1", 5173, "localhost", 5173))
        );
        for bad in [
            "",
            "x",
            "65536",
            "[::1]",
            "3000:localhost",
            "3000:localhost:",
            "3000::80",
            "x:localhost:80",
            "3000:localhost:65536",
            "a:b:3000:localhost:80",
            "[::1:3000:localhost:80",
            "[::1]3000:localhost:80",
            ":3000:localhost:80",
        ] {
            assert!(parse(bad).is_err(), "{bad:?} parsed");
        }
    }
}
