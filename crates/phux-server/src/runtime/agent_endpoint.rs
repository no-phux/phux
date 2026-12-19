//! `AGENT_SESSION_ENDPOINT`: the provider endpoint of one local agent
//! session (`docs/protocol-files.md#agent-provider-endpoints`).
//!
//! The dispatch guard already required `INPUT` on the session's parent
//! Terminal and on the server. This reads, for the program in that
//! Terminal, the registration file its provider's manifest names
//! ([`phux_agent_rules::endpoint`]) under the program's own `HOME` and
//! directories, and answers a loopback URL with its credential or a typed
//! refusal. Nothing here logs, traces, or audits the credential: the answer
//! leaves only as the reply, whose `Debug` is redacted.

use std::io::Read as _;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use phux_agent_rules::endpoint::{EndpointAuthSpec, EndpointSpec, Registration};
use phux_core::resource::ResourceKind;
use phux_protocol::agent_endpoint::{
    EndpointAnswer, EndpointAuth, EndpointRefusalCode as Code, EndpointSecret, ProviderEndpoint,
    loopback_http,
};
use phux_protocol::ids::ResourceId as WireResourceId;
use phux_protocol::wire::frame::{CommandResult, CommandValue, ErrorCode};
use phux_terminal_api::actor::{TerminalHandle, TerminalResource as _};

use crate::state::{ClientId, ServerState, SharedState};

/// Largest registration file read.
const MAX_REGISTRATION_BYTES: u64 = 64 * 1024;
/// How long the liveness probe of the registered port may take.
const PROBE_TIMEOUT: Duration = Duration::from_secs(1);
/// How long querying a pane's foreground process facet may take.
const PROCESS_QUERY_TIMEOUT: Duration = Duration::from_secs(2);

/// What the handler needs from server state, taken under one lock.
struct Target {
    provider: String,
    terminal: Option<TerminalHandle>,
    /// The caller is not on the owner socket, so it reaches the endpoint
    /// only through a forward.
    needs_forward: bool,
    forward_tcp: bool,
    forward_allow: Vec<String>,
}

/// Answer `AGENT_SESSION_ENDPOINT` for `client`.
pub(super) async fn handle(
    state: &SharedState,
    client: ClientId,
    agent_session_id: &WireResourceId,
) -> CommandResult {
    let target = match state.with(|s| resolve(s, client, agent_session_id)) {
        Ok(target) => target,
        Err(refusal) => return refusal,
    };
    let answer = answer(target).await;
    if let EndpointAnswer::Refused(refusal) = &answer {
        tracing::debug!(
            code = refusal.code.as_str(),
            "agent session endpoint refused"
        );
    }
    CommandResult::OkWith(CommandValue::AgentEndpoint(Box::new(answer)))
}

/// The session's provider, its parent Terminal, and the caller's reach. A
/// missing or wrong-kind resource is a command error, like any named
/// resource.
fn resolve(
    s: &ServerState,
    client: ClientId,
    agent_session_id: &WireResourceId,
) -> Result<Target, CommandResult> {
    let not_found = || {
        CommandResult::error(
            ErrorCode::NotFound,
            format!("no agent session {agent_session_id}"),
        )
    };
    let core = s
        .idspace
        .resource_from_wire(agent_session_id)
        .ok_or_else(not_found)?;
    let descriptor = s.registry().resource(core).ok_or_else(not_found)?;
    if descriptor.kind != ResourceKind::AgentSession {
        return Err(CommandResult::error(
            ErrorCode::InvalidCommand,
            format!("{agent_session_id} is not an agent session"),
        ));
    }
    let provider = descriptor
        .agent
        .as_ref()
        .map_or_default(|facet| facet.provider.clone());
    let terminal = descriptor
        .parent
        .and_then(|parent| s.resources().handle(parent))
        .and_then(|handle| handle.terminal().ok().cloned());
    Ok(Target {
        provider,
        terminal,
        needs_forward: !s
            .connection_grant(client)
            .is_some_and(crate::policy::ConnectionGrant::is_owner),
        forward_tcp: s.config().forward.tcp,
        forward_allow: s.config().forward.allow.clone(),
    })
}

async fn answer(target: Target) -> EndpointAnswer {
    let Some(spec) = phux_agent_rules::endpoint::for_provider(&target.provider) else {
        return EndpointAnswer::refused(
            Code::NoEndpoint,
            "this session's provider has no endpoint data",
        );
    };
    if target.needs_forward && !target.forward_tcp {
        return EndpointAnswer::refused(
            Code::ForwardDisabled,
            "this server does not forward TCP (`[forward] tcp = false`), so a remote client \
             cannot reach the endpoint",
        );
    }
    let Some(pid) = program_pid(target.terminal.as_ref()).await else {
        return EndpointAnswer::refused(Code::NoProcess, "the session's pane has no live program");
    };
    let read = tokio::task::spawn_blocking(move || read_for_process(spec, pid)).await;
    let registration = match read {
        Ok(Ok(registration)) => registration,
        Ok(Err(refusal)) => return refusal,
        Err(_) => {
            return EndpointAnswer::refused(Code::Malformed, "the registration read failed");
        }
    };
    endpoint(
        &target.provider,
        spec,
        registration,
        target
            .needs_forward
            .then_some(target.forward_allow.as_slice()),
        process_alive,
        probe,
    )
    .await
}

/// Whether `forward/mod.rs` admits dialing `url:port` without weakening the
/// server's `[forward] allow` boundary (`localhost`, `127.0.0.1`, `[::1]` are
/// always admitted; any other `127/8` alias must be explicitly allowlisted).
fn forward_policy_admits(url: &str, port: u16, allow: &[String]) -> bool {
    let Some(authority) = url.strip_prefix("http://") else {
        return false;
    };
    let host = authority.strip_prefix('[').map_or_else(
        || authority.rsplit_once(':').map(|(h, _)| h),
        |bracketed| bracketed.split_once(']').map(|(h, _)| h),
    );
    let Some(host) = host else {
        return false;
    };
    if phux_protocol::forward::is_localhost_name(host) || host == "127.0.0.1" || host == "::1" {
        return true;
    }
    let literal = if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    allow.iter().any(|entry| entry == &literal)
}

/// The pane's foreground process group leader: the program the user runs
/// there. Bounded so a wedged terminal actor cannot stall endpoint lookup.
async fn program_pid(terminal: Option<&TerminalHandle>) -> Option<i32> {
    let process = tokio::time::timeout(
        PROCESS_QUERY_TIMEOUT,
        crate::runtime::commands::terminal::query_process_facet(terminal?),
    )
    .await
    .ok()??;
    if process.exit.is_some() {
        return None;
    }
    process.foreground.map(|foreground| foreground.pgid)
}

/// Read the registration for the provider's program in the foreground job
/// `leader` leads: its argv and environment from the kernel, then the file.
fn read_for_process(spec: &EndpointSpec, leader: i32) -> Result<Registration, EndpointAnswer> {
    let pid = provider_process(
        spec,
        leader,
        phux_resource::proc_query::group_members,
        phux_resource::proc_query::process_argv,
    );
    let argv = phux_resource::proc_query::process_argv(pid);
    let env = phux_resource::proc_query::process_env(pid, &spec.env_names());
    registration(
        spec,
        argv.as_deref(),
        env.as_deref(),
        nix::unistd::geteuid().as_raw(),
    )
}

/// The provider's own process in the foreground job `leader` leads: the
/// leader when it runs one of the provider's programs, else the first
/// process of that same group that does, else the leader.
///
/// phux's ACP host leads its pane's job and runs the provider (`opencode
/// acp`) as a child in its group, with the environment and arguments the
/// launch profile gave it. Reading the provider rather than the host keeps
/// the private-server check and the registration lookup on the program
/// that actually talks to the service. The search never leaves the pane's
/// foreground group, so it reads no process the pane's own job doesn't
/// run.
fn provider_process(
    spec: &EndpointSpec,
    leader: i32,
    members: impl Fn(i32) -> Vec<i32>,
    argv: impl Fn(i32) -> Option<Vec<String>>,
) -> i32 {
    let is_provider = |pid: &i32| argv(*pid).is_some_and(|argv| spec.names_program(&argv));
    if is_provider(&leader) {
        return leader;
    }
    members(leader)
        .into_iter()
        .find(is_provider)
        .unwrap_or(leader)
}

/// The registration `spec` names for a program with `argv` and `env`
/// (`None`: unreadable), read only from a regular file `euid` owns that no
/// one else can write.
fn registration(
    spec: &EndpointSpec,
    argv: Option<&[String]>,
    env: Option<&[(String, String)]>,
    euid: u32,
) -> Result<Registration, EndpointAnswer> {
    let Some(argv) = argv else {
        return Err(EndpointAnswer::refused(
            Code::NotSharedService,
            "cannot read the program's arguments, so cannot tell whether it uses the shared \
             service",
        ));
    };
    if spec.runs_private_server(argv) {
        return Err(EndpointAnswer::refused(
            Code::NotSharedService,
            "the program runs with a server of its own, not the shared service",
        ));
    }
    let lookup = |name: &str| {
        env?.iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    };
    if lookup("HOME").is_none() {
        return Err(EndpointAnswer::refused(
            Code::NoProcess,
            "cannot read the program's environment",
        ));
    }
    let candidates = spec.candidates(lookup);
    let Some(path) = candidates.iter().find(|path| path.exists()) else {
        return Err(EndpointAnswer::refused(
            Code::Missing,
            format!("no registration at {}", display_paths(&candidates)),
        ));
    };
    let bytes = read_trusted(path, euid)?;
    spec.read_registration(&bytes).map_err(|error| {
        EndpointAnswer::refused(Code::Malformed, format!("{}: {error}", path.display()))
    })
}

fn display_paths(paths: &[PathBuf]) -> String {
    paths
        .iter()
        .map(|path| path.display().to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

/// The bytes of `path`, checked on the opened file: a regular file `euid`
/// owns, writable by no one else, at most [`MAX_REGISTRATION_BYTES`].
fn read_trusted(path: &Path, euid: u32) -> Result<Vec<u8>, EndpointAnswer> {
    let malformed = |why: String| {
        EndpointAnswer::refused(Code::Malformed, format!("{}: {why}", path.display()))
    };
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(nix::fcntl::OFlag::O_NONBLOCK.bits())
        .open(path)
        .map_err(|err| malformed(err.to_string()))?;
    let meta = file.metadata().map_err(|err| malformed(err.to_string()))?;
    if !meta.is_file() || meta.uid() != euid || meta.mode() & 0o022 != 0 {
        return Err(EndpointAnswer::refused(
            Code::Untrusted,
            format!(
                "{} is not a file only this server's user can write",
                path.display()
            ),
        ));
    }
    if meta.len() > MAX_REGISTRATION_BYTES {
        return Err(malformed(format!(
            "larger than {MAX_REGISTRATION_BYTES} bytes"
        )));
    }
    let mut bytes = Vec::new();
    file.take(MAX_REGISTRATION_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|err| malformed(err.to_string()))?;
    if bytes.len() as u64 > MAX_REGISTRATION_BYTES {
        return Err(malformed(format!(
            "larger than {MAX_REGISTRATION_BYTES} bytes"
        )));
    }
    Ok(bytes)
}

/// The endpoint for `registration`, or why it is not one: a loopback HTTP
/// URL, a registered process that is still alive, and a port that accepts.
async fn endpoint<Probe, Fut>(
    provider: &str,
    spec: &EndpointSpec,
    registration: Registration,
    forward_allow: Option<&[String]>,
    alive: impl Fn(i32) -> bool,
    listening: Probe,
) -> EndpointAnswer
where
    Probe: FnOnce(Vec<SocketAddr>) -> Fut,
    Fut: Future<Output = bool>,
{
    let Some((url, port)) = loopback_http(&registration.url) else {
        return EndpointAnswer::refused(
            Code::NotLoopback,
            "the registered URL is not plain HTTP on a loopback address",
        );
    };
    if let Some(allow) = forward_allow
        && !forward_policy_admits(&url, port, allow)
    {
        return EndpointAnswer::refused(
            Code::ForwardDisabled,
            format!(
                "{url} is not admitted by this server's `[forward] allow` policy, so a remote \
                 client cannot reach it"
            ),
        );
    }
    if registration.pid.is_some_and(|pid| !alive(pid)) {
        return EndpointAnswer::refused(Code::Stale, "the registered service has exited");
    }
    if !listening(loopback_addrs(&url, port)).await {
        return EndpointAnswer::refused(
            Code::Stale,
            format!("nothing accepts connections at {url}"),
        );
    }
    let auth = match (&spec.auth, registration.password.clone()) {
        (EndpointAuthSpec::Basic { username }, Some(password)) => EndpointAuth::Basic {
            username: username.clone(),
            password: EndpointSecret::new(password),
        },
        (EndpointAuthSpec::Basic { .. } | EndpointAuthSpec::None, None) => EndpointAuth::None,
        (EndpointAuthSpec::None, Some(_)) => {
            return EndpointAnswer::refused(
                Code::Malformed,
                "the registration carries a password its provider data has no scheme for",
            );
        }
    };
    drop(registration);
    EndpointAnswer::Endpoint(ProviderEndpoint {
        provider: provider.to_owned(),
        url,
        port,
        auth,
    })
}

/// The addresses a normalized loopback URL names.
fn loopback_addrs(url: &str, port: u16) -> Vec<SocketAddr> {
    let v4 = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let v6 = SocketAddr::from((Ipv6Addr::LOCALHOST, port));
    let host = url
        .strip_prefix("http://")
        .and_then(|rest| rest.rsplit_once(':'))
        .map(|(host, _)| host.trim_start_matches('[').trim_end_matches(']'));
    match host.map(str::parse::<IpAddr>) {
        Some(Ok(ip)) => vec![SocketAddr::new(ip, port)],
        _ => vec![v4, v6],
    }
}

/// Whether process `pid` exists (`kill(pid, 0)`; `EPERM` is alive).
fn process_alive(pid: i32) -> bool {
    !matches!(
        nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid), None),
        Err(nix::errno::Errno::ESRCH)
    )
}

/// Whether one of `addrs` accepts a TCP connection within the timeout.
/// Probes multiple loopback addresses concurrently so an IPv6-only listener
/// does not wait out an IPv4 timeout first.
async fn probe(mut addrs: Vec<SocketAddr>) -> bool {
    let policy = phux_config::machine_policy::MachinePolicy::read();
    if policy.transport("probe", None).is_err() {
        return false;
    }
    addrs.retain(|addr| policy.address(false, Some(addr.ip())).is_ok());
    if addrs.len() <= 1 {
        return match addrs.first() {
            Some(addr) => accepts_tcp(*addr).await,
            None => false,
        };
    }
    let mut set = tokio::task::JoinSet::new();
    for addr in addrs {
        set.spawn(accepts_tcp(addr));
    }
    while let Some(res) = set.join_next().await {
        if matches!(res, Ok(true)) {
            set.abort_all();
            return true;
        }
    }
    false
}

async fn accepts_tcp(addr: SocketAddr) -> bool {
    matches!(
        tokio::time::timeout(PROBE_TIMEOUT, tokio::net::TcpStream::connect(addr)).await,
        Ok(Ok(_))
    )
}

#[cfg(test)]
#[path = "agent_endpoint_tests.rs"]
mod tests;
