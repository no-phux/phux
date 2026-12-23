//! Hand the session to a newer `phux mcp` once the server has moved on.
//!
//! An agent starts its tool server once and keeps it for as long as it runs,
//! so after an update to another protocol major every running agent would be
//! left with one the phux server refuses. The first refusal instead starts the
//! phux that is installed now and passes every later message through to it.
//! This process stays only to carry the two streams: replacing it would lose
//! input already read, and the new one still needs its own `initialize`.

use std::ffi::{OsStr, OsString};
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use phux_client::attach::AttachError;
use phux_client::attach::connection::Connection;
use phux_client::other_major::{Older, older_side};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

/// The `initialize` id used with the successor; its answer goes to nobody.
const HANDSHAKE_ID: &str = "phux-successor";
/// How long an installed phux may take to say what it is, or to start.
const START_TIMEOUT: Duration = Duration::from_secs(10);

/// Set for a tool server started to take over. It never starts another: a
/// `phux` that is new beside a `phux-mcp` that is not would do so for ever.
pub(crate) const SUCCESSOR_ENV: &str = "PHUX_MCP_SUCCESSOR";

/// Why no installed phux took over, and what to do about it.
#[derive(Debug)]
pub(crate) struct Unavailable {
    pub(crate) message: String,
    pub(crate) remedy: &'static str,
}

/// Where a newer phux may be, and the server it has to speak to.
#[derive(Debug, Clone)]
pub(crate) struct Installed {
    pub(crate) programs: Vec<OsString>,
    pub(crate) socket: PathBuf,
    /// Whether this program was itself started to take over.
    pub(crate) successor: bool,
}

impl Installed {
    /// The phux beside this program, then the one on `PATH`. An update replaces
    /// the first in place; a package manager may put the new one elsewhere.
    pub(crate) fn here() -> Self {
        let mut programs = vec![crate::cli_adapter::phux_program(), OsString::from("phux")];
        programs.dedup();
        Self {
            programs,
            socket: phux_config::socket::default_socket_path(),
            successor: std::env::var_os(SUCCESSOR_ENV).is_some(),
        }
    }

    /// Start the installed phux when this session's own server refuses this
    /// build as too old. `None` when it does not: `failure` may have quoted
    /// another host.
    ///
    /// `initialize` is what the client sent this program.
    pub(crate) async fn take_over(
        &self,
        failure: &str,
        initialize: Option<&Value>,
    ) -> Option<Result<Successor, Unavailable>> {
        let Older::Client(_) = older_side(failure) else {
            return None;
        };
        let Err(AttachError::IncompatibleProtocol(refusal)) =
            Connection::connect(&self.socket).await
        else {
            return None;
        };
        let Older::Client(major) = older_side(&refusal) else {
            return None;
        };
        Some(self.start(major, initialize).await)
    }

    async fn start(
        &self,
        major: u16,
        initialize: Option<&Value>,
    ) -> Result<Successor, Unavailable> {
        if self.successor {
            return Err(Unavailable {
                message: format!(
                    "the installed phux is incomplete: phux speaks protocol {major}, but the \
                     phux-mcp it starts still speaks {}",
                    phux_protocol::PROTOCOL_VERSION.major
                ),
                remedy: "reinstall phux on this computer, then start this agent again; the \
                         server is fine, leave it running",
            });
        }
        let mut found = Vec::new();
        for program in &self.programs {
            let speaks = protocol_major(program).await;
            if speaks == Some(major) {
                match Successor::start(program, initialize).await {
                    Ok(successor) => return Ok(successor),
                    Err(why) => found.push(why),
                }
                continue;
            }
            let shown = program.display();
            found.push(speaks.map_or_else(
                || format!("{shown} did not say which protocol it speaks"),
                |speaks| format!("{shown} still speaks protocol {speaks}"),
            ));
        }
        Err(Unavailable {
            message: format!(
                "the phux server was updated past these tools, and no installed phux can take \
                 over: {}",
                found.join("; ")
            ),
            remedy: "update phux on this computer, then call the tool again; the server is fine, \
                     leave it running",
        })
    }
}

/// The protocol major `program` speaks.
async fn protocol_major(program: &OsStr) -> Option<u16> {
    let mut command = Command::new(program);
    command
        .args(["runtime-info", "--json"])
        .stdin(Stdio::null())
        .kill_on_drop(true);
    let output = tokio::time::timeout(START_TIMEOUT, command.output()).await;
    let document: Value = serde_json::from_slice(&output.ok()?.ok()?.stdout).ok()?;
    u16::try_from(document["protocol"]["major"].as_u64()?).ok()
}

/// A newer `phux mcp` that answers in this one's place.
#[derive(Debug)]
pub(crate) struct Successor {
    /// Killed with this process.
    _child: Child,
    /// Written by a task of its own, so a full pipe never stops the reading
    /// that empties the other one.
    input: UnboundedSender<String>,
    output: Lines<BufReader<ChildStdout>>,
}

impl Successor {
    async fn start(program: &OsStr, initialize: Option<&Value>) -> Result<Self, String> {
        let shown = program.display();
        let started = async {
            let mut child = Command::new(program)
                .arg("mcp")
                .env(SUCCESSOR_ENV, "1")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .kill_on_drop(true)
                .spawn()?;
            let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
                return Err(std::io::Error::other("it has no input or output"));
            };
            let mut successor = Self {
                _child: child,
                input: feed(input),
                output: BufReader::new(output).lines(),
            };
            if let Some(params) = initialize {
                successor.greet(params).await?;
            }
            Ok(successor)
        };
        tokio::time::timeout(START_TIMEOUT, started)
            .await
            .map_err(|_| format!("{shown} did not start in time"))?
            .map_err(|err| format!("{shown} did not start: {err}"))
    }

    /// Do for the successor what the client already did here.
    async fn greet(&mut self, params: &Value) -> std::io::Result<()> {
        let hello = json!({
            "jsonrpc": "2.0", "id": HANDSHAKE_ID, "method": "initialize", "params": params,
        });
        self.send(&hello.to_string());
        while let Some(line) = self.next().await? {
            let answer: Value = serde_json::from_str(&line).unwrap_or_default();
            if answer["id"] == HANDSHAKE_ID {
                let ready = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
                self.send(&ready.to_string());
                return Ok(());
            }
        }
        Err(std::io::ErrorKind::UnexpectedEof.into())
    }

    /// Pass one message on. One that ended says so through [`Self::next`].
    pub(crate) fn send(&self, message: &str) {
        let _ = self.input.send(format!("{message}\n"));
    }

    /// The next message it writes; `None` once it has ended. Cancel safe.
    pub(crate) async fn next(&mut self) -> std::io::Result<Option<String>> {
        self.output.next_line().await
    }
}

/// Write what is sent to `input` until either end closes.
fn feed(mut input: ChildStdin) -> UnboundedSender<String> {
    let (tx, mut lines) = unbounded_channel::<String>();
    tokio::spawn(async move {
        while let Some(line) = lines.recv().await {
            if input.write_all(line.as_bytes()).await.is_err() || input.flush().await.is_err() {
                return;
            }
        }
    });
    tx
}

#[cfg(test)]
mod tests;
