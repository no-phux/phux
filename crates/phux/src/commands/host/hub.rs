//! Reloading the local hub after a registry change, and reporting it.

use std::path::Path;

use super::super::around::around;
use super::super::enroll::ClientIdentityFiles;
use super::super::satellite;

/// What ensuring `--hub` on this machine's per-user service did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LocalHub {
    /// The installed unit (or restore wrapper) already ran with `--hub`.
    Already,
    /// `--hub` was inserted; every other byte of the unit was left alone.
    Patched,
    /// No unit existed; a hub unit was written and armed, not loaded.
    Installed,
    /// The unit could not be made a hub. The satellite is still registered.
    Skipped(String),
}

impl LocalHub {
    /// Stable token for the satellite-enroll JSON document.
    pub(crate) const fn as_json_str(&self) -> &'static str {
        match self {
            Self::Already => "already",
            Self::Patched => "patched",
            Self::Installed => "installed",
            Self::Skipped(_) => "skipped",
        }
    }
}

/// What telling the running local server about a `[[satellites]]` edit did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum HubReload {
    /// The server confirmed the config-reload doorbell; a running hub has
    /// already re-read `[[satellites]]` (a non-hub server ignores it).
    Signalled,
    /// No server is running here; a hub reads the registry when it starts.
    NoServer,
    /// The doorbell could not be rung or confirmed.
    Failed(String),
}

impl HubReload {
    /// Stable token for the `hub_reload` field of the `--json` documents.
    pub(super) const fn as_json_str(&self) -> &'static str {
        match self {
            Self::Signalled => "signalled",
            Self::NoServer => "no_server",
            Self::Failed(_) => "failed",
        }
    }

    /// Whether the edit still waits for a hub restart.
    pub(super) const fn requires_restart(&self) -> bool {
        matches!(self, Self::Failed(_))
    }

    /// The human line: what a running hub does with the edit now.
    pub(super) fn describe(&self) -> String {
        match self {
            Self::Signalled => {
                "signalled the running server: it re-reads [[satellites]] now and becomes a hub \
                 if it was not one, no restart"
                    .to_owned()
            }
            Self::NoServer => {
                "no server running; the hub reads [[satellites]] when it starts".to_owned()
            }
            Self::Failed(reason) => format!(
                "could not signal the running server ({reason}); \
                 run `phux config reload` or restart the hub"
            ),
        }
    }
}

/// Ring the config-reload doorbell on this machine's server so a running hub
/// re-reads `[[satellites]]` now: it dials added entries, stops removed ones,
/// and leaves every other link and pane alone. A development
/// build never rings the production server.
pub(super) fn reload_local_hub() -> HubReload {
    let socket_path = phux_config::socket::default_socket_path();
    if let Err(refusal) = phux_config::socket::refuse_dev_on_production(&socket_path) {
        return HubReload::Failed(refusal);
    }
    around().reloads(&socket_path)
}

/// The hub here may present the pair of a remote, too. Give it the `fresh` one
/// before that of `old` is removed, or its link ends with it.
pub(super) fn give_hub(old: Option<&Path>, fresh: &ClientIdentityFiles) {
    let (cert, key) = (&fresh.certificate, &fresh.private_key);
    let Some(old) = old.filter(|old| old != cert) else {
        return;
    };
    let config = phux_config::loader::config_path();
    match satellite::replace_identity_at(&config, old, cert, key) {
        Ok(false) => {}
        Ok(true) => {
            let reload = reload_local_hub();
            if reload.requires_restart() {
                warn!(
                    "the hub link has the new certificate: {}",
                    reload.describe()
                );
            }
        }
        Err(why) => warn!(
            "a [[satellites]] entry still names the replaced certificate ({why}); set its \
             client-cert to {} and its client-key to {}",
            cert.display(),
            key.display()
        ),
    }
}

pub(super) fn report_local_hub(hub: Option<&LocalHub>, reload: Option<&HubReload>) {
    if let Some(reload) = reload {
        outln!("  {}", reload.describe());
    }
    match hub {
        Some(LocalHub::Already) => {
            outln!("  local hub service already runs with --hub");
        }
        Some(LocalHub::Patched) => {
            outln!("  local hub service: --hub added; existing listeners kept");
            outln!("  a server already running without --hub dials it after its next restart");
        }
        Some(LocalHub::Installed) => {
            outln!("  local hub service installed with --hub");
        }
        Some(LocalHub::Skipped(reason)) => {
            warn!("host add: could not enable local --hub: {reason}");
            outln!("  Hub route ready once this host runs `phux service install --hub`.");
        }
        None => {
            outln!("  Hub route ready once this host runs `phux service install --hub`.");
        }
    }
}

/// Add the `hub_reload` token to a satellite edit's `--json` document.
pub(super) fn add_hub_reload(doc: &mut serde_json::Value, reload: Option<&HubReload>) {
    if let Some(reload) = reload {
        doc["hub_reload"] = serde_json::Value::String(reload.as_json_str().to_owned());
    }
}
