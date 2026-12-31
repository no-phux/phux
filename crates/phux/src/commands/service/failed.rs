//! Why the systemd unit of a server does not run, for whoever finds no server.

use std::path::Path;
use std::process::Command;

use super::supervision::{Supervision, supervision};
use super::{Manager, systemd_unit};

/// A unit that failed, or that waits to be started once more after it did.
#[derive(Debug)]
pub(crate) struct Failed {
    pub(crate) unit: String,
    /// What the journal says of its last start.
    pub(crate) why: Option<String>,
}

/// The unit for the server on `socket`, if that is what fails. Read-only.
pub(crate) fn failed(socket: &Path) -> Option<Failed> {
    if Manager::host() != Some(Manager::Systemd) || supervision(socket) != Supervision::Stopped {
        return None;
    }
    let unit = systemd_unit();
    let properties = "--property=ActiveState,Result,InvocationID";
    let shown = said("systemctl", &["--user", "show", properties, &unit])?;
    let start = failed_start(&shown)?;
    let of_unit = format!("USER_UNIT={unit}");
    let of_start = format!("USER_INVOCATION_ID={start}");
    // An error names the cause. That it failed at all is only a warning.
    let why = ["err", "warning"].into_iter().find_map(|level| {
        let of = [&*of_unit, &of_start, "-p", level];
        let how = ["--user", "--quiet", "--no-pager", "-n", "1", "-o", "cat"];
        let line = said("journalctl", &[&how[..], &of].concat())?;
        let line = line.lines().next()?.trim();
        let line = line.strip_prefix(&format!("{unit}: ")).unwrap_or(line);
        (!line.is_empty()).then(|| line.to_owned())
    });
    Some(Failed { unit, why })
}

/// The start that failed, if one did.
fn failed_start(shown: &str) -> Option<&str> {
    let of = |key: &str| {
        let mut lines = shown.lines();
        lines.find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
    };
    let fails = match of("ActiveState")? {
        "failed" => true,
        "activating" => of("Result")? != "success",
        _ => false,
    };
    of("InvocationID").filter(|_| fails)
}

fn said(tool: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(tool).args(args).output().ok()?;
    let is_said = output.status.success();
    is_said.then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}
