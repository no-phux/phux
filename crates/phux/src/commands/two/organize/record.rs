//! What the last run asked for, so that it can be taken back.

use std::io;
use std::path::PathBuf;

use phux_protocol::v2::OperationId;
use serde::{Deserialize, Serialize};

use super::super::{EXIT_FAILURE, Refusal, codes};

/// The last run, in the order it was done.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Record {
    /// The key of the host whose sessions it sorted.
    pub(super) host: String,
    pub(super) steps: Vec<Step>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Step {
    pub(super) operation: OperationId,
    /// It made a session, which the server closes but does not undo.
    pub(super) is_new_session: bool,
}

impl Step {
    pub(super) fn made() -> Self {
        Self {
            is_new_session: true,
            ..Self::changed()
        }
    }

    pub(super) fn changed() -> Self {
        Self {
            operation: OperationId::from_bytes(*uuid::Uuid::new_v4().as_bytes()),
            is_new_session: false,
        }
    }
}

/// Not the file of phux 1.x, which has the names of its server in it.
fn path() -> PathBuf {
    phux_config::instance::state_dir().join("organize/last-2.json")
}

fn failed(why: &io::Error) -> Refusal {
    let message = format!("{}: {why}", path().display());
    let remedy = "it says how to take the run back, so nothing is done without it";
    Refusal::new(codes::CLI_ERROR, message, remedy, EXIT_FAILURE)
}

impl Record {
    /// Keep it instead of the one before. Without a step there is none.
    pub(super) fn save(&self) -> Result<(), Refusal> {
        let write = || {
            let path = path();
            if self.steps.is_empty() {
                return std::fs::remove_file(path);
            }
            std::fs::create_dir_all(path.parent().unwrap_or(&path))?;
            let new = path.with_extension("new");
            std::fs::write(&new, serde_json::to_vec(self)?)?;
            std::fs::rename(new, path)
        };
        write().map_err(|why| failed(&why))
    }

    pub(super) fn load() -> Result<Option<Self>, Refusal> {
        match std::fs::read(path()) {
            Err(why) if why.kind() == io::ErrorKind::NotFound => Ok(None),
            read => read
                .and_then(|text| Ok(serde_json::from_slice(&text)?))
                .map(Some)
                .map_err(|why| failed(&why)),
        }
    }
}
