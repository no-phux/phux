//! The windows and programs of this Mac, asked for through the system's own
//! JavaScript. It needs no code of ours that the compiler cannot check.

use std::io::{Error, Result};
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde::de::DeserializeOwned;

/// The windows of all programs: those that are seen, the front one first, and then
/// those that are minimized or on another space.
const WINDOWS: &str = r#"function run() {
  ObjC.import("CoreGraphics");
  const list = which => (ObjC.deepUnwrap(ObjC.castRefToObject(
    $.CGWindowListCopyWindowInfo(which | $.kCGWindowListExcludeDesktopElements, 0))) || [])
    .filter(w => w.kCGWindowLayer === 0);
  const seen = list($.kCGWindowListOptionOnScreenOnly);
  const ids = new Set(seen.map(w => w.kCGWindowNumber));
  const rest = list($.kCGWindowListOptionAll).filter(w => !ids.has(w.kCGWindowNumber));
  return JSON.stringify(seen.concat(rest).map(w => ({
    id: w.kCGWindowNumber, pid: w.kCGWindowOwnerPID, of: w.kCGWindowOwnerName || "",
    title: w.kCGWindowName || "", is_seen: ids.has(w.kCGWindowNumber),
    x: w.kCGWindowBounds.X, y: w.kCGWindowBounds.Y,
    width: w.kCGWindowBounds.Width, height: w.kCGWindowBounds.Height,
  })));
}"#;

/// The programs that run and are called this, or are at this path.
const PROGRAMS: &str = r#"function run(argv) {
  ObjC.import("AppKit");
  const want = argv[0].replace(/\/+$/, "").toLowerCase();
  const apps = ObjC.unwrap($.NSWorkspace.sharedWorkspace.runningApplications);
  return JSON.stringify(apps.filter(app => {
    const path = app.bundleURL.isNil() ? "" : ObjC.unwrap(app.bundleURL.path);
    const name = ObjC.unwrap(app.localizedName) || "";
    const file = path.split("/").pop().replace(/\.app$/, "");
    return [path, name, file].some(one => one.toLowerCase() === want);
  }).map(app => app.processIdentifier));
}"#;

/// Bring a program to the front, or ask it to quit as its menu does.
const TELL: &str = r#"function run(argv) {
  ObjC.import("AppKit");
  const app = $.NSRunningApplication.runningApplicationWithProcessIdentifier(Number(argv[0]));
  if (app.isNil()) return "false";
  return JSON.stringify(argv[1] === "quit" ? app.terminate : app.activateWithOptions(2));
}"#;

/// A window, in points of the whole desktop.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub(crate) struct Window {
    pub(crate) id: u32,
    pub(crate) pid: i32,
    of: String,
    title: String,
    pub(super) is_seen: bool,
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) width: f64,
    pub(crate) height: f64,
}

/// Run a script and read what it says. This waits for it.
fn asks<T: DeserializeOwned>(script: &str, args: &[&str]) -> Result<T> {
    let mut command = Command::new("/usr/bin/osascript");
    command.args(["-l", "JavaScript", "-e", script]).args(args);
    let said = command.output()?;
    if !said.status.success() {
        let why = String::from_utf8_lossy(&said.stderr);
        return Err(Error::other(why.trim().to_owned()));
    }
    Ok(serde_json::from_slice(&said.stdout)?)
}

pub(crate) fn windows() -> Result<Vec<Window>> {
    asks(WINDOWS, &[])
}

pub(crate) fn programs(name: &str) -> Result<Vec<i32>> {
    asks(PROGRAMS, &[name])
}

pub(crate) fn to_front(pid: i32) -> Result<bool> {
    asks(TELL, &[&pid.to_string(), "front"])
}

pub(crate) fn quit(pid: i32) -> Result<bool> {
    asks(TELL, &[&pid.to_string(), "quit"])
}

/// The first window that `name` means: a program, or `PROGRAM:TITLE` with a part
/// of its title.
pub(crate) fn named<'a>(all: &'a [Window], name: &str) -> Option<&'a Window> {
    let (of, title) = name.split_once(':').unwrap_or((name, ""));
    let mut all = all.iter();
    all.find(|window| window.of.eq_ignore_ascii_case(of) && window.title.contains(title))
}

/// The program of `argv`, and what it is given.
pub(crate) fn program(argv: &[String]) -> Result<(&String, &[String])> {
    argv.split_first()
        .ok_or_else(|| Error::other("only Linux has a screen of its own for a terminal"))
}

/// Start another one of that program, and say which it is. One that the person
/// has open is never taken: it is not ours to quit.
pub(crate) fn starts(argv: &[String], cwd: Option<&Path>) -> Result<i32> {
    let (name, more) = program(argv)?;
    let before = programs(name)?;
    // What is a file is opened in it, and all else is for the program.
    let file = |arg: &String| {
        let file = cwd.unwrap_or_else(|| Path::new("/")).join(arg);
        (!arg.starts_with('-') && file.exists()).then_some(file)
    };
    let rest = more.iter().filter(|arg| file(arg).is_none());
    let mut open = Command::new("/usr/bin/open");
    open.args(["-n", "-a", name])
        .args(more.iter().filter_map(file));
    open.arg("--args").args(rest);
    let said = open.output()?;
    if !said.status.success() {
        let why = String::from_utf8_lossy(&said.stderr);
        return Err(Error::other(why.trim().to_owned()));
    }
    let ends = Instant::now() + Duration::from_secs(10);
    while Instant::now() < ends {
        let now = programs(name)?;
        if let Some(new) = now.into_iter().find(|pid| !before.contains(pid)) {
            return Ok(new);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(Error::other(format!(
        "{name} did not start another one of itself"
    )))
}

pub(crate) fn runs(pid: i32) -> bool {
    let pid = rustix::process::Pid::from_raw(pid);
    pid.is_some_and(|pid| rustix::process::test_kill_process(pid).is_ok())
}

/// End it, whatever it does.
pub(crate) fn kills(pid: i32) {
    if let Some(pid) = rustix::process::Pid::from_raw(pid) {
        let _ = rustix::process::kill_process(pid, rustix::process::Signal::KILL);
    }
}

#[cfg(test)]
mod tests {
    use super::{Window, named};

    #[test]
    fn a_window_goes_by_its_program_and_a_part_of_its_title() -> serde_json::Result<()> {
        let window = |id, of, title| {
            serde_json::json!({"id": id, "pid": 1, "of": of, "title": title, "is_seen": true,
                "x": 0, "y": 0, "width": 10, "height": 10})
        };
        let all = [
            window(1, "Notes", "Shopping"),
            window(2, "Safari", "phux"),
            window(3, "Notes", "Ideas"),
        ];
        let all: Vec<Window> = serde_json::from_value(all.to_vec().into())?;
        let id = |name| named(&all, name).map(|window| window.id);
        assert_eq!(id("notes"), Some(1));
        assert_eq!(id("Notes:Ide"), Some(3));
        assert_eq!(id("Mail"), None);
        assert_eq!(id("Safari:Ideas"), None);
        Ok(())
    }
}
