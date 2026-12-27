//! What moving to 2.0 would do with what a 1.x phux keeps, without doing it.
//!
//! The 1.x server is never asked and its files are only read: everything is
//! worked out from copies in a [`Private`] folder. What only a running server
//! knows is said to be unknown.

use std::fmt;
use std::path::{Path, PathBuf};

use phux_config::{MirrorConfigEntry, ProducerConfigEntry};
use phux_work::snapshot::SnapshotError;
use serde::Serialize;

use super::{Error, Old, Report, Source, Standing, convert};
use crate::org_store::store_in;

mod private;
mod rest;
pub(super) mod take;

pub use private::Private;
pub use rest::{Item, UNCHECKED};

/// Why nothing can be said. Nothing was changed.
#[derive(Debug, thiserror::Error)]
pub enum Failure {
    /// phux keeps no records there.
    #[error("there are no 1.x records in {0:?}")]
    NoStore(PathBuf),
    /// The copies need more room than there is.
    #[error("a private copy needs {} free in {dir:?}, and {} are", size(*needed), size(*available))]
    NoSpace {
        /// Where the copies go.
        dir: PathBuf,
        /// Bytes they may take.
        needed: u64,
        /// Bytes that are free.
        available: u64,
    },
    /// Somebody wrote each time while it was copied.
    #[error("the files kept changing while they were copied")]
    Changing,
    /// Making the copies failed.
    #[error("{doing} {path:?}: {source}")]
    Io {
        /// What was being done.
        doing: &'static str,
        /// To what.
        path: PathBuf,
        /// What the system said.
        source: std::io::Error,
    },
    /// The store can't be read.
    #[error("the 1.x store can't be read: {0}")]
    Damaged(String),
    /// The records can't be converted.
    #[error(transparent)]
    Convert(#[from] Error),
}

impl From<SnapshotError> for Failure {
    fn from(error: SnapshotError) -> Self {
        match error {
            SnapshotError::Changing => Self::Changing,
            SnapshotError::NoSpace {
                dir,
                needed,
                available,
            } => Self::NoSpace {
                dir,
                needed,
                available,
            },
            SnapshotError::Io { dir, source } => Self::Io {
                doing: "writing the copy in",
                path: dir,
                source,
            },
            SnapshotError::Sqlite(error) => Self::Damaged(error.to_string()),
            SnapshotError::Damaged(why) => Self::Damaged(why),
        }
    }
}

/// Bytes, for a person.
fn size(bytes: u64) -> String {
    const MB: u64 = 1_000_000;
    if bytes < MB {
        return "less than 1 MB".to_owned();
    }
    format!("{} MB", bytes.div_ceil(MB))
}

/// Where a 1.x phux keeps its things.
#[derive(Debug, Clone)]
pub struct Places {
    /// The store of the server that is looked at.
    pub store: PathBuf,
    /// Mail, claims, missions and decisions.
    pub work: PathBuf,
    /// Tokens of paired devices.
    pub tokens: PathBuf,
    /// Keys that may connect.
    pub keys: PathBuf,
    /// What `--autosave` writes.
    pub autosave: PathBuf,
}

impl Places {
    /// Those of the server on `socket`, in the state directory `state`.
    #[must_use]
    pub fn of(state: &Path, socket: &Path) -> Self {
        Self {
            store: store_in(state, socket),
            work: phux_work::store_path(state),
            tokens: state.join("remote-tokens"),
            keys: state.join("workload-keys"),
            autosave: state.join("workspace.json"),
        }
    }

    /// The folder a person would look in.
    fn folder(&self) -> &Path {
        self.store.parent().unwrap_or(&self.store)
    }
}

/// The sessions phux keeps running for these entries of the config.
#[must_use]
pub fn standing(mirrors: &[MirrorConfigEntry], producers: &[ProducerConfigEntry]) -> Standing {
    let mirrors = mirrors.iter().map(|entry| {
        let mut argv = vec!["phux".to_owned()];
        argv.extend(entry.args());
        (entry.session_name(), argv)
    });
    let producers = producers
        .iter()
        .map(|entry| (entry.session_name(), entry.command.clone()));
    mirrors
        .chain(producers)
        .filter(|(_, argv)| argv.first().is_some_and(|program| !program.is_empty()))
        .collect()
}

/// Whose records were looked at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Server {
    /// Those of a server that runs.
    Running,
    /// Those of a server that doesn't run.
    Stopped,
    /// A copy somebody made.
    Copy,
}

/// Whether a person has to do something.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// No.
    Clear,
    /// They should look at something.
    Look,
}

/// What would become of everything.
#[derive(Debug, Clone, Serialize)]
pub struct Preview {
    /// Whether there is something to look at.
    pub outcome: Outcome,
    /// Whose records these are.
    pub server: Server,
    /// What only a running server knows.
    pub unknown: Vec<&'static str>,
    /// What there is besides the records of the server.
    pub rest: Vec<Item>,
    /// What would become of the records.
    pub report: Report,
}

impl Preview {
    /// Look at what is in `places`, through copies in `private`.
    ///
    /// # Errors
    ///
    /// [`Failure`] when the records of the server can't be looked at.
    pub fn of(places: &Places, standing: &Standing, private: &Private) -> Result<Self, Failure> {
        let folder = places.folder();
        if !places.store.is_file() {
            return Err(Failure::NoStore(folder.to_owned()));
        }
        let taken = take::take(&places.store, private.path(), "org")?;
        let server = if taken.in_use {
            Server::Running
        } else {
            Server::Stopped
        };
        let rest = rest::look(places, private.path());
        Self::new(&taken.copy, folder, server, rest, standing)
    }

    /// Look at `copy`, a snapshot of a store.
    ///
    /// # Errors
    ///
    /// [`Failure`], with [`Error::NotACopy`] when it is a store itself.
    pub fn of_copy(copy: &Path, standing: &Standing) -> Result<Self, Failure> {
        if !copy.is_file() {
            return Err(Failure::NoStore(copy.to_owned()));
        }
        Self::new(copy, copy, Server::Copy, Vec::new(), standing)
    }

    fn new(
        copy: &Path,
        files: &Path,
        server: Server,
        rest: Vec<Item>,
        standing: &Standing,
    ) -> Result<Self, Failure> {
        let source = Source {
            what: "a phux 1.x server".to_owned(),
            files: files.to_owned(),
        };
        let report = convert(&Old::read(copy, source)?, standing)?.report;
        let look = report.needs_a_look() || rest.iter().any(|item| item.fault.is_some());
        Ok(Self {
            outcome: if look { Outcome::Look } else { Outcome::Clear },
            server,
            unknown: unknown(server),
            rest,
            report,
        })
    }
}

fn unknown(server: Server) -> Vec<&'static str> {
    let mut unknown = vec![
        "the numbers of agent conversations, documents and app pictures",
        "which number the next pane would get",
    ];
    if server != Server::Stopped {
        unknown.extend([
            "whether you closed something a moment ago that can still be brought back",
            "whether a device had locked a size; it would take its size again",
        ]);
    }
    unknown
}

impl fmt::Display for Preview {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "What moving to phux 2.0 would do with your things. Nothing was moved or changed."
        )?;
        let files = self.report.files.display().to_string();
        match self.server {
            Server::Running => writeln!(
                f,
                "Your 1.x files are in {files:?}. Your server is running and was left alone.\n"
            )?,
            Server::Stopped => writeln!(
                f,
                "Your 1.x files are in {files:?}. No server is running on them.\n"
            )?,
            Server::Copy => writeln!(f, "This is what is in the copy {files:?}.\n")?,
        }
        self.report.write_table(f, "after")?;
        if !self.report.needs_a_look() {
            writeln!(
                f,
                "\nThese sessions, tabs and blocks all come over fine, with nothing to do \
                 afterwards."
            )?;
            if self.rest.iter().any(|item| item.fate == UNCHECKED) {
                writeln!(f, "What has not been checked is listed at the end.")?;
            }
        }
        self.report.write_notes(f)?;
        writeln!(f, "\nOnly a running server knows")?;
        for what in &self.unknown {
            writeln!(f, "- {what}")?;
        }
        writeln!(
            f,
            "So an @number can come out differently in the real move. That report has the final \
             ones."
        )?;
        if self.server == Server::Copy {
            return writeln!(
                f,
                "\nMail, claims, devices, keys and saved scrollback are in other files, and were \
                 not looked at."
            );
        }
        if !self.rest.is_empty() {
            writeln!(f, "\nBesides these")?;
        }
        self.rest
            .iter()
            .try_for_each(|item| writeln!(f, "- {item}"))
    }
}
