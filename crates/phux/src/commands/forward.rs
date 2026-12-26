//! `phux forward -L`: listen here, carry each connection to a port on the
//! server's loopback (`docs/ssh.md#forwarding-a-port`) through the shared
//! [`LocalForwards`], which also tells the server about each listener so
//! `phux forward ls` shows it. `phux forward @N` forwards a pane's ports the
//! same way. `-R` is in [`super::forward_remote`], and one run serves `-L`,
//! `@N` and `-R` together until Ctrl-C or until another client closes every
//! listener it holds. `phux forward --agent` is in [`super::forward_agent`];
//! `ls` and `close` are in [`super::forward_list`].
use std::process::ExitCode;
use std::sync::Arc;

use phux_client_runtime::control::{ControlOptions, Event, Status};
use phux_client_runtime::local_forward::{Failure, LocalForwards, Port, Remote, Stage};
use phux_client_runtime::runtime::{Client, ClientOptions, Listener, Runtime};
use tokio::sync::Notify;

use super::forward_pane::PaneForward;
use super::forward_remote::Reverses;

/// One `-L` (or `-R`) argument: where to listen and what to reach.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::commands) struct Spec {
    pub(super) bind: String,
    pub(super) local_port: u16,
    pub(super) host: String,
    pub(super) port: u16,
    /// The user spelled the target as a Unix socket's path (`host` is the
    /// path, `port` 0). Only this decides that a socket is dialed.
    pub(super) unix: bool,
}

const USAGE: &str = "expected PORT, [BIND_ADDR:]LOCAL_PORT:REMOTE_HOST:REMOTE_PORT, or [BIND_ADDR:]LOCAL_PORT:/SOCKET";

/// Parse `[bind_addr:]local_port:remote_host:remote_port`, with an IPv6
/// address in brackets as ssh spells it, a lone `port`, which is
/// `port:localhost:port`, or `[bind_addr:]local_port:/path`, a Unix socket
/// target (its `host` is the path and its `port` 0, as the registry spells
/// it).
pub(super) fn parse(spec: &str) -> Result<Spec, String> {
    if let Some(at) = spec.find(":/") {
        return parse_unix(&spec[..at], &spec[at + 1..]);
    }
    let parts = split(spec)?;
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
        unix: false,
    })
}

/// `[bind_addr:]local_port` and a Unix socket's absolute `path`.
fn parse_unix(head: &str, path: &str) -> Result<Spec, String> {
    let parts = split(head)?;
    let (bind, local_port) = match parts[..] {
        [local] => ("127.0.0.1", local),
        [bind, local] if !bind.is_empty() => (bind, local),
        _ => return Err(USAGE.to_owned()),
    };
    Ok(Spec {
        bind: bind.to_owned(),
        local_port: port(local_port)?,
        host: path.to_owned(),
        port: 0,
        unix: true,
    })
}

fn port(text: &str) -> Result<u16, String> {
    text.parse::<u16>().map_err(|_| {
        format!(
            "{text} is not a port; {USAGE}",
            text = crate::output::quoted(text)
        )
    })
}

/// `spec`'s `:`-separated parts, an IPv6 address in brackets as one.
fn split(spec: &str) -> Result<Vec<&str>, String> {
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
    Ok(parts)
}

pub(super) struct Activity(pub(super) Notify);

impl Listener for Activity {
    fn on_activity(&self) {
        self.0.notify_one();
    }
}

/// What one run forwards, parsed before anything is dialed.
pub(in crate::commands) struct Plan {
    pub(in crate::commands) local: Vec<Spec>,
    pub(in crate::commands) reverse: Vec<Spec>,
    pub(in crate::commands) pane: Option<PaneForward>,
    /// The ports the pane listens on, once read.
    pub(in crate::commands) pane_ports: Vec<u16>,
}

impl Plan {
    pub(in crate::commands) fn parse(
        args: &crate::commands::ForwardArgs,
    ) -> Result<Self, ExitCode> {
        let usage = |flag: &str, raw: &str, err: String| {
            error!("{flag} {raw}: {err}");
            ExitCode::from(2)
        };
        let local = args
            .local
            .iter()
            .map(|raw| parse(raw).map_err(|err| usage("-L", raw, err)))
            .collect::<Result<_, _>>()?;
        let reverse = args
            .reverse
            .iter()
            .map(|raw| {
                parse(raw)
                    .and_then(|spec| super::forward_remote::check(&spec).map(|()| spec))
                    .map_err(|err| usage("-R", raw, err))
            })
            .collect::<Result<_, _>>()?;
        let pane = args
            .pane
            .as_deref()
            .map(|raw| PaneForward::parse(raw).map_err(|err| usage("forward", raw, err)))
            .transpose()?;
        Ok(Self {
            local,
            reverse,
            pane,
            pane_ports: Vec::new(),
        })
    }

    pub(in crate::commands) const fn forwards_anything(&self) -> bool {
        !self.local.is_empty() || !self.reverse.is_empty() || self.pane.is_some()
    }
}

/// Every `-L`, `@N` and `-R`, or `--agent` (`yes` skips its per-signature
/// ask); or `ls` or `close`.
pub(crate) fn run(
    args: crate::commands::ForwardArgs,
    socket: Option<std::path::PathBuf>,
) -> ExitCode {
    if let Some(action) = args.action {
        return super::forward_list::run(action, args.remote, socket);
    }
    if let Some(err) = super::policy::locked(phux_config::machine_policy::Feature::Forwarding) {
        return super::json_err::emit(false, &err, 2);
    }
    let mut plan = match Plan::parse(&args) {
        Ok(plan) => plan,
        Err(code) => return code,
    };
    if !plan.forwards_anything() && !args.agent {
        error!("nothing to forward: give -L, -R, a pane (@N), or --agent");
        return ExitCode::from(2);
    }
    let spec = args.remote.with_socket(socket);
    let yes = args.agent.then_some(args.yes);
    let host = spec.remote.clone();
    let (rt, server) = match spec.prepare("forward", false) {
        Ok(value) => value,
        Err(code) => return code,
    };
    // One bounded dial first: the runtime below would redial a server that is
    // not there for longer than PHUX_TIMEOUT, and without its exit code.
    let mut conn = match rt.block_on(server.connect()) {
        Ok(conn) => conn,
        Err(err) => return server.report_unreachable(false, &err, "forward"),
    };
    if let Some(pane) = &plan.pane {
        match rt.block_on(pane.ports(&mut conn)) {
            Ok(ports) => plan.pane_ports = ports,
            Err(why) => {
                error!("{why}");
                return ExitCode::FAILURE;
            }
        }
    }
    drop(conn);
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
        match yes {
            Some(yes) => super::forward_agent::serve(&client, &activity, host, yes).await,
            None => serve(&client, &activity, &plan).await,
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

async fn serve(client: &Arc<Client>, activity: &Activity, plan: &Plan) -> ExitCode {
    let forwards = match start_local(client, plan) {
        Ok(forwards) => forwards,
        Err(code) => return code,
    };
    let mut reverses = match Reverses::start(client, &plan.reverse).await {
        Ok(reverses) => reverses,
        Err(code) => return code,
    };
    if let Some(forwards) = &forwards {
        for forward in forwards.list() {
            outln!(
                "Forwarding {} to {} on the server; Ctrl-C stops",
                forward.local,
                forward.remote
            );
        }
    }
    reverses.print_listening();
    let mut run = Running {
        client,
        forwards: forwards.as_ref(),
        reverses: &mut reverses,
        lost: false,
    };
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => return ExitCode::SUCCESS,
            () = activity.0.notified() => {}
        }
        for event in client.take_events() {
            run.on_event(event).await;
        }
        if run.all_closed() {
            info!(
                "no forward is left: other clients closed them, or the server could not listen again"
            );
            return ExitCode::SUCCESS;
        }
        if client.status().is_terminal() {
            return unreachable_server(client);
        }
    }
}

/// The local forwards for every `-L` and pane port, all or none; `None` when
/// the run has none.
fn start_local(client: &Arc<Client>, plan: &Plan) -> Result<Option<LocalForwards>, ExitCode> {
    if plan.local.is_empty() && plan.pane_ports.is_empty() {
        return Ok(None);
    }
    if !client.with_control(|control| control.forward_supported()) {
        error!(
            "the server does not advertise FORWARD_TCP: upgrade phux on that host, or set \
             `[forward] tcp = true` in its config"
        );
        return Err(ExitCode::FAILURE);
    }
    let wants_unix = plan.local.iter().any(|spec| spec.unix);
    if wants_unix && !client.with_control(|control| control.forward_unix_supported()) {
        error!(
            "the server does not advertise FORWARD_UNIX, so it cannot reach a Unix socket: \
             upgrade phux on that host"
        );
        return Err(ExitCode::FAILURE);
    }
    let forwards = LocalForwards::new(Client::clone(client), Arc::new(report)).map_err(|err| {
        error!("cannot start forwarding: {err}");
        ExitCode::FAILURE
    })?;
    // One that is taken fails the run; dropping `forwards` stops the rest.
    for spec in &plan.local {
        let bind = (spec.bind.as_str(), spec.local_port);
        let listened = if spec.unix {
            forwards.listen_unix(bind, spec.host.clone())
        } else {
            let remote = Remote {
                host: spec.host.clone(),
                port: spec.port,
            };
            forwards.listen(bind, remote)
        };
        if let Err(err) = listened {
            error!("cannot listen on {}:{}: {err}", spec.bind, spec.local_port);
            return Err(ExitCode::FAILURE);
        }
    }
    // A pane's port keeps its number here when it is free.
    for &port in &plan.pane_ports {
        if let Err(err) = forwards.ensure(port, Port::Prefer) {
            error!("cannot forward the pane's port {port}: {err}");
            return Err(ExitCode::FAILURE);
        }
    }
    Ok(Some(forwards))
}

/// A run's forwards and the outage it is in, if any.
struct Running<'a> {
    client: &'a Arc<Client>,
    forwards: Option<&'a LocalForwards>,
    reverses: &'a mut Reverses,
    lost: bool,
}

impl Running<'_> {
    /// Act on one client event. A forward lost to it is warned about; the
    /// run goes on while any is left.
    async fn on_event(&mut self, event: Event) {
        let closed = self
            .forwards
            .map_or_default(|forwards| forwards.handle_event(&event));
        for closed in closed {
            warn!(
                "another client closed the forward on {}; nothing more reaches {}",
                closed.local, closed.remote
            );
        }
        self.reverses.on_event(self.client, &event);
        match event {
            // Once per outage: every failed redial reports again.
            Event::ConnectionLost { .. } if !self.lost => {
                self.lost = true;
                warn!("lost the phux connection; open connections were closed, reconnecting");
            }
            // A new connection holds no server listener: listen again.
            Event::StatusChanged(Status::Attached) if self.lost => {
                self.lost = false;
                info!("reconnected");
                self.reverses.relisten().await;
            }
            _ => {}
        }
    }

    /// Whether another client closed every listener this run held.
    fn all_closed(&self) -> bool {
        let local_gone = self
            .forwards
            .is_none_or(|forwards| forwards.list().is_empty());
        !self.lost && local_gone && self.reverses.all_closed()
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
            unix: host.starts_with('/'),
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
        // A Unix socket target: its path, colons and all, and port 0.
        assert_eq!(
            parse("8080:/run/app.sock"),
            Ok(spec("127.0.0.1", 8080, "/run/app.sock", 0))
        );
        assert_eq!(
            parse("[::1]:8080:/tmp/a:b.sock"),
            Ok(spec("::1", 8080, "/tmp/a:b.sock", 0))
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
            ":/run/app.sock",
            "x:/run/app.sock",
            "a:b:8080:/run/app.sock",
        ] {
            assert!(parse(bad).is_err(), "{bad:?} parsed");
        }
    }
}
