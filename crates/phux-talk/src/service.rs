//! The server that an agent in a terminal uses.

use std::fs::OpenOptions;
use std::io::{self, Read as _};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use hyper::header::HeaderValue;
use nix::fcntl::OFlag;
use nix::unistd::geteuid;
use phux_agent_rules::endpoint::{EndpointAuthSpec, EndpointSpec, Registration, for_provider};
use phux_protocol::agent_endpoint::loopback_http;
use phux_resource::proc_query::{
    group_members, has_ended, process_argv, process_env, process_start_time,
};
use thiserror::Error;

/// The one provider whose API this speaks.
const OPENCODE: &str = "opencode";
/// Most bytes of the file that says where it listens.
const MAX_FILE_BYTES: u64 = 64 * 1024;

/// Where the agent's own server is found. It holds no password and prints no
/// secret: the file that has it is read for each connection anew, as that
/// server writes another one when it starts again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Service {
    spec: &'static EndpointSpec,
    /// Where the file may be. The first that is there counts.
    files: Vec<PathBuf>,
    /// The program that uses it, and when that started: its number is given to
    /// another one some day.
    program: (i32, Option<u64>),
}

impl Service {
    /// The one that `provider` uses, which runs in the process group `leader`
    /// of a terminal. That it is not up now is no reason to refuse it.
    ///
    /// This reads files and the table of processes, and blocks meanwhile. Two
    /// that are found for the same program are equal.
    ///
    /// # Errors
    ///
    /// [`NoService`] says which.
    pub fn of(provider: &str, leader: i32) -> Result<Self, NoService> {
        if provider != OPENCODE {
            return Err(NoService::NoApi);
        }
        let spec = for_provider(provider).ok_or(NoService::NoApi)?;
        let (pid, argv) = program(spec, leader).ok_or(NoService::NotInFront)?;
        if spec.runs_private_server(&argv) {
            return Err(NoService::Private);
        }
        let env = process_env(pid, &spec.env_names()).ok_or(NoService::NotInFront)?;
        let named = |name: &str| {
            let found = env.iter().find(|(key, _)| key == name);
            found.map(|(_, value)| value.as_str())
        };
        let files = spec.candidates(named);
        if files.is_empty() {
            return Err(NoService::NotInFront);
        }
        let program = (pid, process_start_time(pid));
        Ok(Self {
            spec,
            files,
            program,
        })
    }

    /// Where it listens now, and what lets phux in there.
    pub(crate) fn find(&self) -> Result<Found, NotFound> {
        let file = self.files.iter().find(|file| file.exists());
        let bytes = read_trusted(file.ok_or(NotFound::Down)?)?;
        let read = self.spec.read_registration(&bytes);
        let registration = read.map_err(|_| NotFound::Unreadable)?;
        let gone = |pid| has_ended(pid) || process_start_time(pid).is_none();
        if registration.pid.is_some_and(gone) {
            return Err(NotFound::Down);
        }
        let (url, port) = loopback_http(&registration.url).ok_or(NotFound::Elsewhere)?;
        Ok(Found {
            addresses: addresses(&url, port),
            host: url.trim_start_matches("http://").to_owned(),
            lets_in: self.lets_in(&registration)?,
        })
    }

    fn lets_in(&self, registration: &Registration) -> Result<Option<HeaderValue>, NotFound> {
        let (EndpointAuthSpec::Basic { username }, Some(password)) =
            (&self.spec.auth, &registration.password)
        else {
            return Ok(None);
        };
        let both = STANDARD.encode(format!("{username}:{password}"));
        let value = HeaderValue::from_str(&format!("Basic {both}"));
        let mut value = value.map_err(|_| NotFound::Unreadable)?;
        value.set_sensitive(true);
        Ok(Some(value))
    }

    /// One whose file is `file`.
    #[cfg(test)]
    pub(crate) fn at(file: PathBuf) -> Option<Self> {
        Some(Self {
            spec: for_provider(OPENCODE)?,
            files: vec![file],
            program: (1, None),
        })
    }
}

/// The agent's own process in a group: the leader, or the first that the leader
/// started, as a wrapper does.
fn program(spec: &EndpointSpec, leader: i32) -> Option<(i32, Vec<String>)> {
    let members = group_members(leader).into_iter();
    let mut named = members.filter_map(|pid| Some((pid, process_argv(pid)?)));
    named.find(|(_, argv)| spec.names_program(argv))
}

/// Where a server listens.
pub(crate) struct Found {
    /// Those to try, in this order.
    pub(crate) addresses: Vec<SocketAddr>,
    /// What it is called in a request.
    pub(crate) host: String,
    /// The header that lets phux in. It holds the password.
    pub(crate) lets_in: Option<HeaderValue>,
}

/// Why a server is not found now. It says why to a person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub(crate) enum NotFound {
    #[error("OpenCode's background service is not running")]
    Down,
    #[error("the file of OpenCode's background service is not safe: others can write to it")]
    Unsafe,
    #[error("the file of OpenCode's background service can't be read")]
    Unreadable,
    #[error("OpenCode's service is not on this computer")]
    Elsewhere,
}

/// Read a file that only this user can have written.
fn read_trusted(path: &Path) -> Result<Vec<u8>, NotFound> {
    // Without this a pipe in its place would hold phux up.
    let flags = OFlag::O_NONBLOCK.bits();
    let file = OpenOptions::new().read(true).custom_flags(flags).open(path);
    let file = file.map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => NotFound::Down,
        _ => NotFound::Unreadable,
    })?;
    let about = file.metadata().map_err(|_| NotFound::Unreadable)?;
    if !about.is_file() || about.uid() != geteuid().as_raw() || about.mode() & 0o022 != 0 {
        return Err(NotFound::Unsafe);
    }
    let mut bytes = Vec::new();
    let read = file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes);
    match read {
        Ok(length) if length as u64 <= MAX_FILE_BYTES => Ok(bytes),
        _ => Err(NotFound::Unreadable),
    }
}

/// The addresses that a loopback address names.
fn addresses(url: &str, port: u16) -> Vec<SocketAddr> {
    let host = url.trim_start_matches("http://").rsplit_once(':');
    let host = host.map(|(host, _)| host.trim_matches(['[', ']']));
    match host.map(str::parse::<IpAddr>) {
        Some(Ok(ip)) => vec![(ip, port).into()],
        _ => vec![
            (Ipv4Addr::LOCALHOST, port).into(),
            (Ipv6Addr::LOCALHOST, port).into(),
        ],
    }
}

/// Why there is no server to talk with. It says why to a person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum NoService {
    /// phux knows no way to talk with this agent.
    #[error("phux can only show this agent in its terminal")]
    NoApi,
    /// Another program has the terminal, or nobody can say which.
    #[error("the agent is not in front in its terminal")]
    NotInFront,
    /// It runs with a server of its own, which nobody else finds.
    #[error("this agent was started with a server of its own; start it without that to chat here")]
    Private,
}

#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;
