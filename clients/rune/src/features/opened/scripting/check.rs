//! `--check-applescript REPORT`: the app scripts itself, the way a person's
//! script would, and writes what each command answered to REPORT, then
//! quits. `cargo xtask qualify` runs it on the packaged app against a temp
//! server, so a dictionary that doesn't load, a code or a cocoa key the
//! code doesn't answer, or a command that never resumes fails the release
//! rather than a person's script.
//!
//! Each command is compiled and run by `NSAppleScript` on a worker thread
//! of this app, so its Apple events go to the app's own event loop and
//! Cocoa scripting answers them on the main thread, as a person's script
//! would be; an app's events to itself ask no one's consent, where those
//! of a process it starts (`osascript`) wait on the Automation prompt. It
//! aims at the app by its bundle's path and first reads the sessions back:
//! they must be this window's, or nothing else is sent, so a person's own
//! phux never gets the check's commands.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::desk::Desk;

/// A session the check creates, in a folder of its own.
const SESSION: &str = "qual-as";
/// How long one command may take before the check calls it hung.
const PATIENCE: Duration = Duration::from_secs(20);

/// One command of the check: its name, the `AppleScript` inside the
/// app's `tell` block, and what its answer must be.
struct Step {
    name: &'static str,
    script: String,
    expect: Expect,
}

enum Expect {
    /// It succeeds and prints exactly this.
    Prints(String),
    /// It succeeds and prints a count of at least this.
    AtLeast(usize),
    /// It succeeds.
    Succeeds,
    /// It fails, saying this.
    Fails(&'static str),
}

/// The check's commands, for the sessions the window lists (`names`) and
/// a folder for the new session.
fn steps(names: &[String], folder: &Path) -> Vec<Step> {
    let step = |name, script: &str, expect| Step {
        name,
        script: script.to_owned(),
        expect,
    };
    let folder = quoted(&folder.display().to_string());
    vec![
        // Read-only, and first: the app that answers is this one.
        step(
            "sessions",
            "set AppleScript's text item delimiters to \", \"\nreturn (name of every session) as text",
            Expect::Prints(names.join(", ")),
        ),
        step(
            "new-session",
            &format!("get name of (new session named \"{SESSION}\" at POSIX file \"{folder}\")"),
            Expect::Prints(SESSION.to_owned()),
        ),
        step("count", "count sessions", Expect::AtLeast(names.len() + 1)),
        step("show", &format!("show \"{SESSION}\""), Expect::Succeeds),
        step(
            "current-session",
            "get name of current session",
            Expect::Prints(SESSION.to_owned()),
        ),
        step(
            "run-command",
            "get name of (run command \"true\")",
            Expect::Prints(SESSION.to_owned()),
        ),
        step(
            "perform",
            "perform action id \"split-right\"",
            Expect::Succeeds,
        ),
        step("show-session", "show current session", Expect::Succeeds),
        step(
            "unknown-action",
            "perform \"nope\"",
            Expect::Fails("No phux action is called nope."),
        ),
    ]
}

/// `text` inside an `AppleScript` string literal.
fn quoted(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}

/// What one command did, against what it had to.
fn judge(expect: &Expect, status: Option<bool>, out: &str, err: &str) -> Result<(), String> {
    let Some(succeeded) = status else {
        return Err(format!("no answer within {} s", PATIENCE.as_secs()));
    };
    match (expect, succeeded) {
        (Expect::Fails(message), false) if err.contains(message) => Ok(()),
        (Expect::Fails(message), _) => Err(format!("expected the error \"{message}\"")),
        (_, false) => Err(format!("failed: {err}")),
        (Expect::Prints(wanted), true) if out == wanted => Ok(()),
        (Expect::Prints(wanted), true) => Err(format!("printed \"{out}\", not \"{wanted}\"")),
        (Expect::AtLeast(least), true) => match out.parse::<usize>() {
            Ok(count) if count >= *least => Ok(()),
            _ => Err(format!(
                "printed \"{out}\", not a count of at least {least}"
            )),
        },
        (Expect::Succeeds, true) => Ok(()),
    }
}

/// `errAETimeout`: the command had no answer within `PATIENCE`.
const TIMED_OUT: i64 = -1712;

/// Run `script` in a `tell` block for the app at `bundle`, in this process
/// on this worker thread; whether it succeeded (`None` when it had no
/// answer in time), and what it answered or the error it raised.
#[allow(unsafe_code)]
fn tell(bundle: &Path, script: &str) -> (Option<bool>, String, String) {
    use objc2::rc::{Allocated, Retained};
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::NSString;

    let source = format!(
        "with timeout of {} seconds\ntell application \"{}\"\n{script}\nend tell\nend timeout",
        PATIENCE.as_secs(),
        quoted(&bundle.display().to_string()),
    );
    let text =
        |value: Option<Retained<NSString>>| value.map_or_else(String::new, |t| t.to_string());
    objc2::rc::autoreleasepool(|_| {
        let source = NSString::from_str(&source);
        let mut error: Option<Retained<AnyObject>> = None;
        // Safety: `NSAppleScript`'s documented initializer and executor,
        // one instance on one thread; `executeAndReturnError:` fills the
        // error dictionary only when it returns nil.
        let answer: Option<Retained<AnyObject>> = unsafe {
            let made: Allocated<AnyObject> = msg_send![class!(NSAppleScript), alloc];
            let script: Option<Retained<AnyObject>> = msg_send![made, initWithSource: &*source];
            let Some(script) = script else {
                return (
                    Some(false),
                    String::new(),
                    "the script didn't compile".to_owned(),
                );
            };
            msg_send![&*script, executeAndReturnError: &mut error]
        };
        if let Some(answer) = answer {
            // Safety: `NSAppleEventDescriptor`'s documented getter.
            let out = text(unsafe { msg_send![&*answer, stringValue] });
            return (Some(true), out, String::new());
        }
        let Some(error) = error else {
            return (Some(false), String::new(), String::new());
        };
        let key = |name: &str| NSString::from_str(name);
        // Safety: the error is an `NSDictionary` of the documented keys.
        let (message, number) = unsafe {
            let message: Option<Retained<NSString>> =
                msg_send![&*error, objectForKey: &*key("NSAppleScriptErrorMessage")];
            let number: Option<Retained<AnyObject>> =
                msg_send![&*error, objectForKey: &*key("NSAppleScriptErrorNumber")];
            let number: i64 = number.map_or(0, |n| msg_send![&*n, longLongValue]);
            (text(message), number)
        };
        let status = (number != TIMED_OUT).then_some(false);
        (status, String::new(), format!("{message} ({number})"))
    })
}

/// Run each step in order; one that fails before any session is created
/// (the read-back) stops the check, so nothing is sent to another app.
fn run(bundle: &Path, names: &[String], folder: &Path) -> Value {
    let mut results = Vec::new();
    let mut ok = true;
    for step in steps(names, folder) {
        let start = Instant::now();
        let (status, out, err) = tell(bundle, &step.script);
        let verdict = judge(&step.expect, status, &out, &err);
        ok &= verdict.is_ok();
        let first = results.is_empty();
        results.push(json!({
            "name": step.name, "script": step.script, "ok": verdict.is_ok(),
            "why": verdict.err(), "stdout": out, "stderr": err,
            "ms": start.elapsed().as_millis(),
        }));
        if first && !ok {
            break;
        }
    }
    json!({
        "ok": ok, "pid": std::process::id(), "bundle": bundle.display().to_string(),
        "transport": "NSAppleScript on a worker thread; Apple events to this app",
        "steps": results,
    })
}

/// The app's bundle, when it runs from one: scripts find the dictionary
/// there.
#[allow(unsafe_code)]
fn bundle() -> Option<PathBuf> {
    use objc2::rc::Retained;
    use objc2::{class, msg_send};
    use objc2_foundation::NSString;
    // Safety: `NSBundle`'s documented class method and getter.
    let path: Option<Retained<NSString>> = unsafe {
        let main: Retained<objc2::runtime::AnyObject> = msg_send![class!(NSBundle), mainBundle];
        msg_send![&*main, bundlePath]
    };
    let path = PathBuf::from(path?.to_string());
    let app = path.extension().is_some_and(|e| e == "app");
    app.then_some(path)
}

/// The report: what the check found, or why it couldn't run. A report that
/// couldn't be written is missing, which fails the check as surely.
fn write(report: &Path, value: &Value) {
    let text = serde_json::to_vec_pretty(value).unwrap_or_default();
    let _ = std::fs::write(report, text);
}

/// Where the check stands.
#[derive(Debug)]
pub(crate) struct Check {
    report: PathBuf,
    /// The clock when it began waiting for the session it was opened on.
    since: Option<f64>,
}

/// How long the check waits for the window to show a session.
const READY: f64 = 30.0;

impl Desk {
    /// Script this app once it shows a session, write `report`, and quit.
    pub(crate) fn check_applescript(&mut self, report: PathBuf) {
        self.features.opened.check = Some(Check {
            report,
            since: None,
        });
    }

    /// Start the check once the window shows a session; true when it did.
    pub(in crate::features::opened) fn follow_check(&mut self, clock: f64) -> bool {
        let Some(check) = self.features.opened.check.as_mut() else {
            return false;
        };
        let since = *check.since.get_or_insert(clock);
        let shown = self.selected_session_name().is_some();
        if !shown && clock - since < READY {
            return false;
        }
        let Some(check) = self.features.opened.check.take() else {
            return false;
        };
        let Some(app) = self.machines.window.clone() else {
            return false;
        };
        let names: Vec<String> = self
            .script_view()
            .sessions
            .into_iter()
            .map(|s| s.name)
            .collect();
        let folder = std::env::temp_dir().join(format!("phux-applescript-{}", std::process::id()));
        // Who is running, before anything is sent: the qualifier stops this
        // process by its PID should the check hang.
        write(
            &check.report,
            &json!({"running": true, "pid": std::process::id()}),
        );
        std::thread::spawn(move || {
            let value = match bundle() {
                _ if !shown => json!({"ok": false, "why": "the window never showed a session"}),
                None => json!({"ok": false, "why": "the app isn't running from its bundle"}),
                Some(bundle) => {
                    let _ = std::fs::create_dir_all(&folder);
                    run(&bundle, &names, &folder)
                }
            };
            write(&check.report, &value);
            app.update(|_, tx| tx.quit());
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_step_is_judged_by_what_it_must_answer() {
        let prints = Expect::Prints("qual-as".to_owned());
        assert_eq!(judge(&prints, Some(true), "qual-as", ""), Ok(()));
        assert!(judge(&prints, Some(true), "other", "").is_err());
        assert!(judge(&prints, Some(false), "", "-2700").is_err());
        assert!(
            judge(&prints, None, "", "")
                .unwrap_err()
                .contains("no answer")
        );
        assert_eq!(judge(&Expect::AtLeast(2), Some(true), "3", ""), Ok(()));
        assert!(judge(&Expect::AtLeast(2), Some(true), "1", "").is_err());
        let fails = Expect::Fails("No phux action is called nope.");
        let said = "execution error: No phux action is called nope. (-2700)";
        assert_eq!(judge(&fails, Some(false), "", said), Ok(()));
        assert!(judge(&fails, Some(true), "", "").is_err());
    }

    #[test]
    fn the_check_reads_back_first_and_quotes_its_folder() {
        let names = ["rune-qualification".to_owned()];
        let steps = steps(&names, Path::new("/tmp/a \"b\""));
        assert_eq!(steps[0].name, "sessions");
        assert!(matches!(&steps[0].expect, Expect::Prints(p) if p == "rune-qualification"));
        assert!(steps[1].script.contains(r#"POSIX file "/tmp/a \"b\"""#));
        assert_eq!(quoted(r"a\b"), r"a\\b");
    }
}
