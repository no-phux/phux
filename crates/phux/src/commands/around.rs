//! What the commands that pair computers need of the phux around them.
//!
//! They work on files and dial other computers. The blocks, the service and the
//! server on this computer are for others, and whoever runs these commands says
//! here how to reach them.

use std::io;
use std::path::Path;
use std::process::ExitCode;
use std::sync::OnceLock;

use phux_client::attach::AttachError;
use phux_client::upgrade::UpgradeAck;
use phux_core::block::{BlockKey, BlockRef};
use phux_protocol::v2::host::Reviewed;
use serde_json::Value;

use super::host::{HubReload, LocalHub};
use super::json_err::{Refusal, codes};
use super::remote::RemoteEntry;
use crate::exit_codes::EXIT_FAILURE;

/// A block that somebody is to be invited to.
pub(crate) struct Invited {
    pub(crate) block: BlockRef,
    /// What a person calls it.
    pub(crate) called: String,
    /// Whether what is typed there is said, and never run.
    pub(crate) is_chat: bool,
    /// Whether this runs in no block of that server, and was started in none.
    pub(crate) is_outside: bool,
}

/// A phux that has the rest. What one does not have is refused.
pub(crate) trait Around: Sync {
    /// The block that `target` means on the server at `socket`. It has to be one
    /// that others can be let into from here, and with `starts` one that is still
    /// there when its program has ended.
    fn invited(&self, _target: &str, _starts: bool, _socket: &Path) -> Result<Invited, ExitCode> {
        error!("{ALONE}");
        Err(ExitCode::FAILURE)
    }

    /// What runs when `block` is started now, on the server at `socket`.
    fn starts(&self, _block: BlockKey, _socket: &Path) -> Result<Reviewed, String> {
        Err(ALONE.to_owned())
    }

    /// Have the server at `socket` start anew in its place.
    fn upgrades(&self, _socket: &Path) -> Result<UpgradeAck, AttachError> {
        Err(AttachError::Io(io::Error::other(ALONE)))
    }

    /// Have the server at `socket` read its config again.
    fn reloads(&self, _socket: &Path) -> HubReload {
        HubReload::Failed(ALONE.to_owned())
    }

    /// Have the service of this computer link others for its users.
    fn is_hub(&self) -> LocalHub {
        LocalHub::Skipped(ALONE.to_owned())
    }

    /// The checklist of `host`, which was just added. It has to come soon.
    fn works_on(&self, _host: &str) -> Result<Value, Refusal> {
        Err(Refusal::new(codes::CLI_ERROR, ALONE, "", EXIT_FAILURE))
    }

    /// Attach to the computer that was added as `name`.
    fn attaches(&self, _name: &str, _entry: &RemoteEntry) -> ExitCode {
        error!("{ALONE}");
        ExitCode::FAILURE
    }
}

const ALONE: &str = "only `phux` itself can do this";

struct Nobody;

impl Around for Nobody {}

static AROUND: OnceLock<&'static dyn Around> = OnceLock::new();

/// Say who is around, once and before anything else.
pub(crate) fn set(around: &'static dyn Around) {
    let _ = AROUND.set(around);
}

pub(super) fn around() -> &'static dyn Around {
    AROUND.get().copied().unwrap_or(&Nobody)
}
