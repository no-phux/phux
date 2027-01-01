//! What this phux does for the commands that pair computers.

use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use phux_client::attach::AttachError;
use phux_client::upgrade::UpgradeAck;
use phux_core::block::BlockKey;
use phux_protocol::v2::host::Reviewed;
use serde_json::Value;

use super::around::{Around, Invited};
use super::config::{ReloadRingError, ring_config_reload};
use super::host::{HubReload, LocalHub};
use super::json_err::Refusal;
use super::remote::RemoteEntry;
use super::upgrade::{LiveUpgrade, request_with_retry};
use super::{cli_runtime, remote_attach, service, verbs};

/// How long `host add` waits for the new host's checklist.
const ASK_TIMEOUT: Duration = Duration::from_secs(10);

/// All of phux.
pub(crate) struct Phux;

impl Around for Phux {
    fn invited(&self, target: &str, starts: bool, socket: &Path) -> Result<Invited, ExitCode> {
        verbs::guests_block(target, starts, socket)
    }

    fn starts(&self, block: BlockKey, socket: &Path) -> Result<Reviewed, String> {
        verbs::what_starts(block, socket)
    }

    fn upgrades(&self, socket: &Path) -> Result<UpgradeAck, AttachError> {
        LiveUpgrade::new(socket, false).and_then(|mut env| request_with_retry(&mut env))
    }

    fn reloads(&self, socket: &Path) -> HubReload {
        let Ok(rt) = cli_runtime() else {
            return HubReload::Failed("could not build a runtime".to_owned());
        };
        match rt.block_on(ring_config_reload(socket)) {
            Ok(_) => HubReload::Signalled,
            Err(ReloadRingError::NoServer(err)) if err.is_no_server() => HubReload::NoServer,
            Err(ReloadRingError::NoServer(err)) => HubReload::Failed(err.to_string()),
            Err(ReloadRingError::Unconfirmed(refusal) | ReloadRingError::Refused(refusal)) => {
                HubReload::Failed(refusal)
            }
        }
    }

    fn is_hub(&self) -> LocalHub {
        service::ensure_local_hub()
    }

    fn works_on(&self, host: &str) -> Result<Value, Refusal> {
        verbs::checklist_of(host, ASK_TIMEOUT)
    }

    fn attaches(&self, name: &str, entry: &RemoteEntry) -> ExitCode {
        remote_attach::run_registered(name, entry, None)
    }
}
