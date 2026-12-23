//! macOS: running instances and polite quits through the system's
//! JavaScript automation bridge to `AppKit`; no bindings, no `unsafe`.

use std::process::Command;

/// Whether a running app is `want`: by its bundle's path when `want` is a
/// path (an app outside `/Applications`, as a build is), else by its name.
const MATCHES: &str = r#"function matches(app, want) {
  if (want.includes("/")) {
    const url = app.bundleURL;
    return !url.isNil() && ObjC.unwrap(url.path) === want.replace(/\/+$/, "");
  }
  return (ObjC.unwrap(app.localizedName) || "").toLowerCase() === want.toLowerCase();
}"#;

const PIDS: &str = r#"function run(argv) {
  ObjC.import("AppKit");
  const apps = $.NSWorkspace.sharedWorkspace.runningApplications;
  const pids = [];
  for (let i = 0; i < apps.count; i++) {
    const app = apps.objectAtIndex(i);
    if (matches(app, argv[0])) pids.push(app.processIdentifier);
  }
  return JSON.stringify(pids);
}"#;

const QUIT: &str = r#"function run(argv) {
  ObjC.import("AppKit");
  const app = $.NSRunningApplication.runningApplicationWithProcessIdentifier(Number(argv[0]));
  if (app.isNil() || !matches(app, argv[1])) return "not ours";
  return app.terminate ? "quit" : "refused";
}"#;

/// The windows on screen as `{id, pid, layer}`.
pub(crate) const WINDOWS: &str = r#"ObjC.import("CoreGraphics");
const list = $.CGWindowListCopyWindowInfo($.kCGWindowListOptionOnScreenOnly | $.kCGWindowListExcludeDesktopElements, 0);
const windows = ObjC.deepUnwrap(ObjC.castRefToObject(list)) || [];
JSON.stringify(windows.map(w => ({ id: w.kCGWindowNumber, pid: w.kCGWindowOwnerPID, layer: w.kCGWindowLayer })));"#;

fn jxa(script: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new("/usr/bin/osascript")
        .args(["-l", "JavaScript", "-e", script])
        .args(args)
        .output()
        .map_err(|err| format!("could not run osascript: {err}"))?;
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The pids of every running app named `name`, or whose bundle is at the
/// path `name`.
pub(super) fn pids(name: &str) -> Result<Vec<u32>, String> {
    serde_json::from_str(jxa(&format!("{MATCHES}\n{PIDS}"), &[&absolute(name)])?.trim())
        .map_err(|err| format!("could not list running apps: {err}"))
}

/// Ask `pid` to quit as the user would, if it is still `name`.
pub(super) fn quit(pid: u32, name: &str) {
    let _ = jxa(
        &format!("{MATCHES}\n{QUIT}"),
        &[&pid.to_string(), &absolute(name)],
    );
}

/// A path names its bundle as `AppKit` reports it: absolute and resolved.
fn absolute(name: &str) -> String {
    if !name.contains('/') {
        return name.to_owned();
    }
    std::fs::canonicalize(name).map_or_else(|_| name.to_owned(), |p| p.display().to_string())
}

/// The on-screen window listing, for [`super::window_of_pid`].
pub(crate) fn windows() -> String {
    jxa(WINDOWS, &[]).unwrap_or_default()
}
