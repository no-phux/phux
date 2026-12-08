//! `AppleScript` on the packaged app: its dictionary is valid, and the app
//! answers it. The app is opened through `LaunchServices` against the temp
//! server with `--check-applescript`, scripts itself with
//! `/usr/bin/osascript` (as the process responsible for it, so macOS asks
//! no one), writes `applescript.json` and quits. Every command must have
//! answered as it should: a code or a cocoa key the code doesn't answer,
//! or a command that never resumes, fails the release here.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use anyhow::Result;
use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use serde_json::Value;

use super::{MARKER, fail, path};
use crate::isolated::{Clean, poll};

/// Apple's dictionary DTD, which `xmllint` validates the sdef against.
const DTD: &str = "/System/Library/DTDs/sdef.dtd";
const LSREGISTER: &str = "/System/Library/Frameworks/CoreServices.framework/Frameworks/\
    LaunchServices.framework/Support/lsregister";

/// The dictionary is valid: `xmllint` against Apple's DTD, and `sdp`, which
/// reads it the way the system does, compiles it to a header in `scratch`.
pub(crate) fn sdef(sdef: &Path, scratch: &Path) -> Result<()> {
    let run = |program: &str, args: &[&str]| -> Result<()> {
        let out = Command::new(program).args(args).output()?;
        if out.status.success() {
            return Ok(());
        }
        let said = String::from_utf8_lossy(&out.stderr);
        Err(fail(format!(
            "{program} refused {}: {said}",
            sdef.display()
        )))
    };
    let file = path(sdef);
    run("/usr/bin/xmllint", &["--noout", "--dtdvalid", DTD, &file])?;
    let header = path(&scratch.join("phux-sdef.h"));
    run("/usr/bin/sdp", &["-f", "h", "-o", &header, &file])
}

/// Whether `pid` still runs (`kill -0`).
fn alive(pid: i32) -> bool {
    kill(Pid::from_raw(pid), None).is_ok()
}

/// The report, once the app wrote one; `ok` is set once it finished.
fn report(file: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(file).ok()?).ok()
}

/// What failed, from a finished report; nothing when every step passed.
pub(crate) fn failures(report: &Value) -> Vec<String> {
    let steps = report["steps"].as_array().map_or(&[][..], Vec::as_slice);
    let mut failed: Vec<String> = steps
        .iter()
        .filter(|step| step["ok"] != Value::Bool(true))
        .map(|step| format!("{}: {}", step["name"], step["why"]))
        .collect();
    if report["ok"] != Value::Bool(true) && failed.is_empty() {
        failed.push(report["why"].as_str().unwrap_or("no step ran").to_owned());
    }
    failed
}

/// Open `app` against `socket`, wait for its report, and judge it.
pub(crate) fn check(app: &Path, socket: &Path, scratch: &Path, clean: &Clean) -> Result<()> {
    sdef(&app.join("Contents/Resources/phux.sdef"), scratch)?;
    let file = scratch.join("applescript.json");
    let mut open = Command::new("/usr/bin/open");
    open.args(["-n", "-g"]).arg(app);
    for (key, value) in &clean.0 {
        open.arg("--env").arg(format!("{key}={value}"));
    }
    open.arg("--args").arg("--socket").arg(socket);
    open.args(["--session", MARKER, "--check-applescript"])
        .arg(&file);
    let opened = open.status()?.success();
    let result = if opened {
        wait(&file)
    } else {
        Err(fail("open could not start the app"))
    };
    // LaunchServices learned the unpacked copy: forget it, so links and
    // `application id` keep finding the installed app.
    let _ = Command::new(LSREGISTER).arg("-u").arg(app).status();
    result
}

/// Wait for the finished report (nine commands of up to 20 s each), then
/// for the app to quit; a hung app is stopped by the PID it reported.
fn wait(file: &Path) -> Result<()> {
    let finished = |value: &Option<Value>| value.as_ref().is_some_and(|v| v.get("ok").is_some());
    poll(
        2400,
        Duration::from_millis(100),
        || finished(&report(file)),
        || Ok(()),
    )?;
    let value = report(file);
    let pid = value
        .as_ref()
        .and_then(|v| v["pid"].as_i64())
        .and_then(|pid| i32::try_from(pid).ok());
    if let Some(pid) = pid {
        let quit = poll(100, Duration::from_millis(100), || !alive(pid), || Ok(()))?;
        if !quit {
            let _ = kill(Pid::from_raw(pid), Signal::SIGTERM);
        }
    }
    let Some(value) = value.filter(|v| finished(&Some(v.clone()))) else {
        return Err(fail("the AppleScript check never finished"));
    };
    match failures(&value)[..] {
        [] => Ok(()),
        ref failed => Err(fail(format!("AppleScript: {}", failed.join("; ")))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shipped dictionary passes the checks `package` and `qualify`
    /// run, and a broken one doesn't.
    #[test]
    fn the_sdef_is_valid_and_a_broken_one_is_refused() {
        if !Path::new(DTD).is_file() {
            return; // Not macOS: no DTD, no sdp.
        }
        let scratch = tempfile::tempdir().unwrap_or_else(|e| unreachable!("{e}"));
        let shipped = crate::paths::rune().join("packaging/phux.sdef");
        assert!(sdef(&shipped, scratch.path()).is_ok());
        let text = std::fs::read_to_string(&shipped).unwrap_or_default();
        let broken = scratch.path().join("broken.sdef");
        let bad = text.replacen(
            "<cocoa class=\"PhuxRuneShowCommand\"/>",
            "<cocoa clas=\"x\"/>",
            1,
        );
        assert!(std::fs::write(&broken, bad).is_ok());
        assert!(sdef(&broken, scratch.path()).is_err());
    }

    #[test]
    fn a_report_fails_on_any_step_and_on_none() {
        let passed = serde_json::json!({"ok": true, "steps": [{"name": "count", "ok": true}]});
        assert!(failures(&passed).is_empty());
        let step = serde_json::json!({"ok": false,
            "steps": [{"name": "count", "ok": false, "why": "no answer within 20 s"}]});
        assert_eq!(failures(&step), ["\"count\": \"no answer within 20 s\""]);
        let none = serde_json::json!({"ok": false, "why": "the app isn't running from its bundle"});
        assert_eq!(failures(&none), ["the app isn't running from its bundle"]);
    }
}
