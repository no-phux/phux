//! What a piece of Lua may reach outside the Lua state.
//!
//! Rex gives every plugin the user's full privileges, and so does phux for
//! `init.lua`: [`Capabilities::ALL`] is the default. A host that loads a
//! plugin on its own gives it the [`Capabilities`] the plugin declared,
//! starting from [`Capabilities::NONE`]:
//!
//! ```toml
//! [capabilities]
//! exec = ["git", "fzf"]        # programs rex.exec and panes may start; true for any
//! read = ["~/notes"]           # files Lua may read, require, or load; true for any
//! write = ["~/notes/inbox"]    # files Lua may write, remove, or rename; true for any
//! network = false              # other servers (rex.server) and URLs (client.url.open)
//! ```
//!
//! What is refused fails with an error that starts with
//! `capability denied: <capability>:` and says how to grant it.
//!
//! Typing into a terminal (`pane.send_key`, a terminal's `write`, a new
//! block's `initial_input`) runs whatever the shell there does, so it needs
//! `exec = true`. Native modules (`package.loadlib`, C modules through
//! `require`) and precompiled chunks run outside every check here, so only
//! a piece of Lua with every capability may load them.

use std::ffi::OsString;
use std::fmt;
use std::path::{Component, Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;

use crate::host::Args;

/// What Rex calls whoever makes terminals, and the kind it makes.
pub(crate) const CREATOR: &str = "com.superlogical.terminal";

/// Whether a flavor is one of a terminal: `CREATOR.shell` as Rex says it, or
/// `CREATOR/shell`. Another creator's name may begin the same.
pub(crate) fn makes(flavor: &str) -> bool {
    let Some(rest) = flavor.strip_prefix(CREATOR) else {
        return false;
    };
    rest.is_empty() || rest.starts_with('/') || (rest.starts_with('.') && !rest.contains('/'))
}

/// Some of a kind of thing, or all of it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(from = "RawGrant<T>")]
#[serde(bound(deserialize = "T: Deserialize<'de>"))]
pub enum Grant<T> {
    /// Every one.
    All,
    /// Only these; none when empty.
    Only(Vec<T>),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawGrant<T> {
    Bool(bool),
    List(Vec<T>),
}

impl<T> From<RawGrant<T>> for Grant<T> {
    fn from(raw: RawGrant<T>) -> Self {
        match raw {
            RawGrant::Bool(true) => Self::All,
            RawGrant::Bool(false) => Self::Only(Vec::new()),
            RawGrant::List(items) => Self::Only(items),
        }
    }
}

impl<T> Grant<T> {
    /// Nothing.
    pub const NONE: Self = Self::Only(Vec::new());

    const fn is_all(&self) -> bool {
        matches!(self, Self::All)
    }
}

const fn deny<T>() -> Grant<T> {
    Grant::NONE
}

/// What a piece of Lua may reach. See the [module docs](self).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Capabilities {
    /// Programs `rex.exec` and new panes may start, by the name or path
    /// given as the first argument: `"git"` allows `{ "git", ... }`,
    /// and `"/usr/bin/git"` allows exactly that path.
    #[serde(default = "deny")]
    pub exec: Grant<String>,
    /// Files and folders Lua may read, `require`, or load, with everything
    /// under a folder. `~/` is the home folder; a relative path is taken
    /// from the current folder when the runtime starts.
    #[serde(default = "deny")]
    pub read: Grant<PathBuf>,
    /// Files and folders Lua may write, create, remove, or rename.
    #[serde(default = "deny")]
    pub write: Grant<PathBuf>,
    /// Other servers, through `rex.server`, and URLs, through
    /// `client.url.open`.
    #[serde(default)]
    pub network: bool,
}

impl Default for Capabilities {
    /// [`Self::ALL`], as in Rex.
    fn default() -> Self {
        Self::ALL
    }
}

/// A refused capability: the error a Lua caller sees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Denied {
    /// `exec`, `fs.read`, `fs.write`, `network`, or `native`.
    pub capability: &'static str,
    /// What was refused and how to grant it.
    pub detail: String,
}

impl fmt::Display for Denied {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "capability denied: {}: {}", self.capability, self.detail)
    }
}

impl std::error::Error for Denied {}

impl Denied {
    fn new(capability: &'static str, detail: impl Into<String>) -> Self {
        Self {
            capability,
            detail: detail.into(),
        }
    }
}

/// Client actions and server methods that type into a terminal.
const TYPES: &[&str] = &["pane.send_key", "com.superlogical.terminal.write"];

/// Methods that reach whatever a block's creator offers, so no single grant says
/// what they do.
const REACHES_ANYTHING: &[&str] = &["block.call"];

/// Client actions that open a URL.
const OPENS_URL: &[&str] = &["client.url.open"];

impl Capabilities {
    /// Everything, as Rex gives every plugin.
    pub const ALL: Self = Self {
        exec: Grant::All,
        read: Grant::All,
        write: Grant::All,
        network: true,
    };

    /// Nothing outside the Lua state and the `rex` API.
    pub const NONE: Self = Self {
        exec: Grant::NONE,
        read: Grant::NONE,
        write: Grant::NONE,
        network: false,
    };

    /// Whether this is [`Self::ALL`]: nothing to check.
    #[must_use]
    pub fn is_all(&self) -> bool {
        *self == Self::ALL
    }

    /// These capabilities with `~/` expanded, relative paths taken from
    /// `base`, and symbolic links resolved, as the checks compare them.
    #[must_use]
    pub fn resolved(mut self, base: &Path) -> Self {
        for grant in [&mut self.read, &mut self.write] {
            if let Grant::Only(paths) = grant {
                *paths = paths
                    .iter()
                    .filter_map(|path| resolve(base, path))
                    .collect();
            }
        }
        self
    }

    /// Whether `argv0` may start, as `rex.exec` or a pane's command.
    ///
    /// # Errors
    ///
    /// [`Denied`] with capability `exec`.
    pub fn check_exec(&self, argv0: &str) -> Result<(), Denied> {
        let Grant::Only(programs) = &self.exec else {
            return Ok(());
        };
        if programs.iter().any(|p| p == argv0) {
            return Ok(());
        }
        Err(Denied::new(
            "exec",
            format!(
                "{argv0:?} is not a program this Lua may run; grant it with exec = [{argv0:?}]"
            ),
        ))
    }

    /// Whether Lua may read `path`.
    ///
    /// # Errors
    ///
    /// [`Denied`] with capability `fs.read`.
    pub fn check_read(&self, path: &Path) -> Result<(), Denied> {
        check_path(&self.read, path, "fs.read", "read")
    }

    /// Whether Lua may write, create, remove, or rename `path`.
    ///
    /// # Errors
    ///
    /// [`Denied`] with capability `fs.write`.
    pub fn check_write(&self, path: &Path) -> Result<(), Denied> {
        check_path(&self.write, path, "fs.write", "write")
    }

    /// Whether Lua may reach another server or open a URL.
    ///
    /// # Errors
    ///
    /// [`Denied`] with capability `network`, naming `what`.
    pub fn check_network(&self, what: &str) -> Result<(), Denied> {
        if self.network {
            return Ok(());
        }
        Err(Denied::new(
            "network",
            format!("{what} needs network = true"),
        ))
    }

    /// Whether Lua may load native code or precompiled chunks.
    ///
    /// # Errors
    ///
    /// [`Denied`] with capability `native`, naming `what`.
    pub fn check_native(&self, what: &str) -> Result<(), Denied> {
        if self.is_all() {
            return Ok(());
        }
        Err(Denied::new(
            "native",
            format!("{what} runs outside every capability check, so it needs every capability"),
        ))
    }

    /// Whether Lua may call the server method or client action `name` with
    /// `args`: the programs it starts, the text it types, the URLs it opens.
    ///
    /// # Errors
    ///
    /// [`Denied`] for the first capability it lacks.
    pub fn check_call(&self, name: &str, args: &Args) -> Result<(), Denied> {
        if self.is_all() {
            return Ok(());
        }
        if REACHES_ANYTHING.contains(&name) {
            return Err(unknown_reach(name));
        }
        if OPENS_URL.contains(&name) {
            self.check_network(name)?;
        }
        if TYPES.contains(&name) {
            self.check_typing(name)?;
        }
        for value in args.values() {
            self.check_value(name, value)?;
        }
        self.check_launch(name, args)
    }

    fn check_typing(&self, what: &str) -> Result<(), Denied> {
        if self.exec.is_all() {
            return Ok(());
        }
        Err(Denied::new(
            "exec",
            format!("{what} types into a terminal, whose shell runs it, so it needs exec = true"),
        ))
    }

    /// Looks through nested layouts and options for what a block starts.
    fn check_value(&self, name: &str, value: &Value) -> Result<(), Denied> {
        match value {
            Value::Object(map) => {
                self.check_launch(name, map)?;
                map.values().try_for_each(|v| self.check_value(name, v))
            }
            Value::Array(items) => items.iter().try_for_each(|v| self.check_value(name, v)),
            _ => Ok(()),
        }
    }

    /// `command`, `shell`, and `initial_input` in one table of options.
    fn check_launch(&self, name: &str, options: &Args) -> Result<(), Denied> {
        let flavor = options.get("flavor").and_then(Value::as_str);
        if flavor.is_some_and(|flavor| !makes(flavor)) {
            return Err(unknown_reach(&format!("{name} with another flavor")));
        }
        match options.get("command") {
            Some(Value::Array(argv)) => {
                if let Some(argv0) = argv.first().and_then(Value::as_str) {
                    self.check_exec(argv0)?;
                }
            }
            Some(Value::String(line)) if !line.is_empty() => {
                // A command line runs through a shell, which could run anything.
                self.check_typing(&format!("{name} with a command line"))?;
            }
            _ => {}
        }
        if let Some(shell) = options.get("shell").and_then(Value::as_str) {
            self.check_exec(shell)?;
        }
        if options
            .get("initial_input")
            .and_then(Value::as_str)
            .is_some_and(|text| !text.is_empty())
        {
            self.check_typing(&format!("{name} with initial_input"))?;
        }
        Ok(())
    }
}

/// Only its creator knows what a block of another kind reaches.
fn unknown_reach(what: &str) -> Denied {
    let why = format!("{what} may do whatever its creator can, so it needs every capability");
    Denied::new("exec", why)
}

fn check_path(
    grant: &Grant<PathBuf>,
    path: &Path,
    capability: &'static str,
    field: &str,
) -> Result<(), Denied> {
    // What opens a path may read it only up to a NUL byte, and so open another
    // file than the one that is looked at here.
    if path.as_os_str().as_encoded_bytes().contains(&0) {
        return Err(Denied::new(capability, "a path can't hold a NUL byte"));
    }
    let Grant::Only(allowed) = grant else {
        return Ok(());
    };
    let base = std::env::current_dir().unwrap_or_default();
    // Only a grant knows `~/`: for what opens the path it is a folder like any other.
    let Some(path) = real(&base.join(path)) else {
        let detail = format!("{} goes through too many links", path.display());
        return Err(Denied::new(capability, detail));
    };
    if allowed.iter().any(|a| path.starts_with(a)) {
        return Ok(());
    }
    Err(Denied::new(
        capability,
        format!(
            "{} is outside what this Lua may {field}; grant it with {field} = [{:?}]",
            path.display(),
            path.display().to_string()
        ),
    ))
}

/// A granted `path` made absolute, with `~/` expanded, as [`real`] has it.
fn resolve(base: &Path, path: &Path) -> Option<PathBuf> {
    let path = path
        .strip_prefix("~")
        .map_or_else(|_| path.to_path_buf(), |rest| home().join(rest));
    real(&base.join(path))
}

/// As many links as a path may go through.
const MOST_LINKS: usize = 40;

/// An absolute `path` without links, `.` and `..`, or nothing when its links
/// go on for too long. It is walked as the system walks it: `..` after a link
/// leaves the folder that the link leads to, and a link counts also when
/// nothing is there yet. So no link inside a granted folder leads out of it.
fn real(path: &Path) -> Option<PathBuf> {
    let mut walked = PathBuf::new();
    let mut links = 0;
    let mut left = parts(path);
    while let Some(part) = left.pop() {
        if part == ".." {
            walked.pop();
            continue;
        }
        let next = walked.join(part);
        let Ok(to) = std::fs::read_link(&next) else {
            walked = next;
            continue;
        };
        links += 1;
        if links > MOST_LINKS {
            return None;
        }
        // The root, which an absolute one begins with, replaces `walked`.
        left.extend(parts(&to));
    }
    Some(spelled(walked))
}

/// The parts of a path but for `.`, the first one last.
fn parts(path: &Path) -> Vec<OsString> {
    let parts = path.components().rev();
    let parts = parts.filter(|part| *part != Component::CurDir);
    parts.map(|part| part.as_os_str().to_owned()).collect()
}

/// The longest part that exists as the disk spells it: some tell no upper from
/// lower case.
fn spelled(walked: PathBuf) -> PathBuf {
    let mut existing = walked.as_path();
    let mut rest = Vec::new();
    loop {
        if let Ok(real) = existing.canonicalize() {
            return rest.iter().rev().fold(real, |p, part| p.join(part));
        }
        match (existing.parent(), existing.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_owned());
                existing = parent;
            }
            _ => return walked,
        }
    }
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(PathBuf::new, PathBuf::from)
}

#[cfg(test)]
mod tests;
