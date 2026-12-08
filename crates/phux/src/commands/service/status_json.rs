//! `phux service status --json`: the same answer as the human report, as
//! fields.
//!
//! ```json
//! {"schema_version":1,"supported":true,"installed":true,
//!  "unit":"/Users/me/Library/LaunchAgents/dev.phux.server.plist",
//!  "state":"running","running":true,"armed":false}
//! ```
//!
//! `state` is `not_installed`, `armed` (installed with `--adopt`, waiting
//! for the running server to exit), `running`, or `stopped`. Any state is
//! an answer, so it exits 0; only a failed query exits 1, with the error
//! document.

use std::process::ExitCode;

use super::{
    Manager, Subject, SupervisionState, clear_adoption_pending, probe_unit, profile_suffix,
    supervision_state,
};

/// The schema version of the status document.
const SCHEMA_VERSION: u32 = 1;

pub(super) fn run() -> ExitCode {
    let Some(manager) = Manager::host() else {
        return crate::output::json(&serde_json::json!({
            "schema_version": SCHEMA_VERSION,
            "supported": false,
            "installed": false,
            "unit": null,
            "state": "not_installed",
            "running": false,
            "armed": false,
        }));
    };
    let unit_path = match manager.unit_path(profile_suffix().as_deref()) {
        Ok(path) => path,
        Err(err) => {
            error!("service: {err}");
            return ExitCode::FAILURE;
        }
    };
    let unit = unit_path.display().to_string();
    if !unit_path.exists() {
        return crate::output::json(&document(&unit, false, "not_installed", false, false));
    }
    let armed = matches!(
        supervision_state(Subject::Unit),
        SupervisionState::Armed { .. }
    );
    let running = match probe_unit(manager) {
        Ok(output) => output.status.success(),
        Err(err) => {
            error!("service: could not query the init system: {err}");
            return ExitCode::FAILURE;
        }
    };
    if armed && running {
        // A running job under an armed record means the hand-over completed.
        clear_adoption_pending();
    }
    let state = match (armed && !running, running) {
        (true, _) => "armed",
        (false, true) => "running",
        (false, false) => "stopped",
    };
    crate::output::json(&document(&unit, true, state, running, armed && !running))
}

fn document(
    unit: &str,
    installed: bool,
    state: &str,
    running: bool,
    armed: bool,
) -> serde_json::Value {
    serde_json::json!({
        "schema_version": SCHEMA_VERSION,
        "supported": true,
        "installed": installed,
        "unit": unit,
        "state": state,
        "running": running,
        "armed": armed,
    })
}
