//! The drivers' contracts; real Swift, Rust and simulator runs are CI gates.

mod build;
mod downloads;
mod identity;
mod native_assets;
mod ota;
mod swift;
mod tailnet;

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};

use super::run::{Checkout, Env, Host, Layout, Step};
use super::tailnet::{Payload, prepare};

/// A recorded tool run.
#[derive(Debug, Clone)]
pub(super) struct Call {
    pub name: String,
    pub command: Vec<String>,
    pub env: Env,
}

/// A host whose runs are recorded and answered by `respond`, with no
/// network; `tailnet`, when set, stands in for the `SwiftPM` build.
type Respond = Box<dyn FnMut(&Call) -> Result<String>>;

pub(super) struct Fake {
    pub layout: Layout,
    pub calls: Vec<Call>,
    pub respond: Respond,
    pub tailnet: Option<Payload>,
    pub fetched: Option<Vec<u8>>,
    pub fetches: usize,
}

impl Fake {
    pub(super) fn new(respond: impl FnMut(&Call) -> Result<String> + 'static) -> Self {
        Self {
            layout: Checkout.layout(),
            calls: Vec::new(),
            respond: Box::new(respond),
            tailnet: None,
            fetched: None,
            fetches: 0,
        }
    }

    /// The first recorded command `pick` accepts.
    pub(super) fn command(&self, pick: impl Fn(&[String]) -> bool) -> Vec<String> {
        let found = self.calls.iter().find(|call| pick(&call.command));
        found.expect("a matching command").command.clone()
    }
}

impl Host for Fake {
    fn run(&mut self, step: Step<'_>) -> Result<String> {
        let (name, command, env) = (step.name.to_owned(), step.command, step.env.clone());
        let call = Call { name, command, env };
        self.calls.push(call.clone());
        (self.respond)(&call)
    }

    fn layout(&self) -> Layout {
        self.layout.clone()
    }

    fn fetch(&mut self, _url: &str, _limit: u64) -> Result<Vec<u8>> {
        self.fetches += 1;
        self.fetched.clone().context("the network is not used here")
    }

    fn apple_environment(&mut self) -> Result<Env> {
        // An engine for this host, which no iOS build may link.
        let env = [("HOME", "/home"), ("GHOSTTY_DIR", "/host")];
        Ok(env.map(|(key, value)| (key.into(), value.into())).into())
    }

    fn tailnet(&mut self, out: &Path, env: &Env, sim: bool, release: bool) -> Result<Payload> {
        match &self.tailnet {
            Some(payload) => Ok(payload.clone()),
            None => prepare(self, out, env, sim, release),
        }
    }
}

pub(super) fn temporary() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::Builder::new()
        .prefix("rune path ")
        .tempdir()
        .unwrap();
    let path = dir.path().to_path_buf();
    (dir, path)
}

/// The value after `flag` in `command`.
pub(super) fn after(command: &[String], flag: &str) -> String {
    let at = command.iter().position(|arg| arg == flag).expect(flag);
    command[at + 1].clone()
}

pub(super) fn holds(command: &[String], item: &str) -> bool {
    command.iter().any(|arg| arg == item)
}

pub(super) fn plist_bytes(value: &impl serde::Serialize) -> Vec<u8> {
    let mut bytes = Vec::new();
    plist::to_writer_xml(&mut bytes, value).unwrap();
    bytes
}
