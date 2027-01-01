//! Diagnostics under `--json`.
//!
//! `phux help json` promises that a failure leaves stdout empty and puts one
//! JSON error object on stderr. A verb that reports through `error!`,
//! `warn!` or `hint!` instead of `json_err` would break that with prose, so
//! under `--json` those lines are held here rather than printed:
//!
//! * A held error becomes the one error document when the process exits
//!   with a failure and no verb has written one (code `cli_error`, its
//!   hints as the remedy, the real exit status as `exit_code`).
//! * Held warnings ride on whichever error document is written, as
//!   `warnings`, so the failure is still one line.
//! * When the verb succeeds, or once it starts writing its document to
//!   stdout, held lines print as they always have: success is not part of
//!   the stderr contract, and a stream's warnings should not wait for exit.

use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use super::Severity;
use crate::commands::json_err::{CliError, codes, error_line};

/// The remedy of a `cli_error` whose verb gave no hint.
const GENERIC_REMEDY: &str =
    "fix what the message names and retry; `phux doctor` checks the install";

/// One held diagnostic: its severity, message, and remedies.
struct Held {
    severity: Severity,
    message: String,
    hints: Vec<String>,
}

#[derive(Default)]
struct State {
    held: Vec<Held>,
    /// An error document went to stderr; held errors repeat it.
    reported: bool,
    /// The verb has written to stdout: notes print as they come.
    streaming: bool,
}

static STATE: Mutex<State> = Mutex::new(State {
    held: Vec::new(),
    reported: false,
    streaming: false,
});

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether diagnostics are held: this invocation asked for `--json`.
pub(super) fn holding() -> bool {
    static JSON: OnceLock<bool> = OnceLock::new();
    *JSON.get_or_init(crate::argv::json_output_requested)
}

/// Set once stdout has been written, so later writes skip the lock.
static STREAMING: AtomicBool = AtomicBool::new(false);

/// Hold a diagnostic, or say it should print now (`false`): a note once the
/// verb is streaming its document.
pub(super) fn hold(severity: Severity, message: &str, hints: &[&str]) -> bool {
    let mut state = state();
    if state.streaming && !matches!(severity, Severity::Error) {
        return false;
    }
    state.held.push(Held {
        severity,
        message: message.to_owned(),
        hints: hints.iter().map(|hint| (*hint).to_owned()).collect(),
    });
    true
}

/// Attach a remedy to the last held diagnostic; `false` when none is held
/// and it should print now.
pub(super) fn hold_hint(line: &str) -> bool {
    let mut state = state();
    let streaming = state.streaming;
    match state.held.last_mut() {
        Some(last) if !streaming || matches!(last.severity, Severity::Error) => {
            last.hints.push(line.to_owned());
            true
        }
        _ => false,
    }
}

/// The verb began its stdout document: print the held notes and stop
/// holding them. Held errors wait for the exit status.
pub(super) fn started_stdout() {
    if STREAMING.swap(true, Ordering::Relaxed) {
        return;
    }
    let mut state = state();
    if state.streaming {
        return;
    }
    state.streaming = true;
    let notes = take(&mut state, |held| !matches!(held.severity, Severity::Error));
    drop(state);
    print_all(notes);
}

/// The one error line for `err`, carrying any held warnings, and remember
/// that the failure has been reported.
#[must_use]
pub fn error_document(err: &CliError, exit_code: u8) -> String {
    let mut state = state();
    state.reported = true;
    let warnings: Vec<String> = take(&mut state, |held| matches!(held.severity, Severity::Warn))
        .into_iter()
        .map(|held| held.message)
        .collect();
    drop(state);
    let line = error_line(err, exit_code);
    if warnings.is_empty() {
        return line;
    }
    serde_json::from_str::<serde_json::Value>(&line).map_or(line, |mut document| {
        document["warnings"] = warnings.into();
        document.to_string()
    })
}

/// Settle what is held at exit: on a failure no document reported, the
/// held errors become the one error line; otherwise they print as prose.
pub fn finish(code: ExitCode) {
    let status = (0..=u8::MAX)
        .find(|status| ExitCode::from(*status) == code)
        .unwrap_or(1);
    let (held, reported) = {
        let mut state = state();
        (std::mem::take(&mut state.held), state.reported)
    };
    if status == 0 {
        print_all(held);
        return;
    }
    if reported {
        return;
    }
    let (errors, notes): (Vec<Held>, Vec<Held>) = held
        .into_iter()
        .partition(|held| matches!(held.severity, Severity::Error));
    if errors.is_empty() {
        print_all(notes);
        return;
    }
    let message = errors
        .iter()
        .map(|held| held.message.as_str())
        .collect::<Vec<_>>()
        .join("; ");
    let hints: Vec<&str> = errors
        .iter()
        .flat_map(|held| held.hints.iter().map(String::as_str))
        .collect();
    let remedy = if hints.is_empty() {
        GENERIC_REMEDY.to_owned()
    } else {
        hints.join("\n")
    };
    state().held = notes;
    let err = CliError::new(codes::CLI_ERROR, message, remedy);
    // One unstyled JSON document is the stderr protocol.
    eprintln!("{}", error_document(&err, status));
}

/// A `--json` report whose verb failed with only stdout prose to say why:
/// that prose becomes the held error, unless an error is already held or
/// reported.
pub(super) fn fail_with_prose(lines: &[&str]) {
    let mut state = state();
    let explained = state.reported
        || state
            .held
            .iter()
            .any(|held| matches!(held.severity, Severity::Error));
    if explained {
        return;
    }
    let (message, hints) = lines
        .split_first()
        .map_or(("the command failed", &[][..]), |(first, rest)| {
            (*first, rest)
        });
    state.held.push(Held {
        severity: Severity::Error,
        message: message.to_owned(),
        hints: hints.iter().map(|hint| (*hint).to_owned()).collect(),
    });
}

fn take(state: &mut State, wanted: impl Fn(&Held) -> bool) -> Vec<Held> {
    let (taken, kept) = std::mem::take(&mut state.held)
        .into_iter()
        .partition(|held| wanted(held));
    state.held = kept;
    taken
}

fn print_all(held: Vec<Held>) {
    for held in held {
        super::print_diagnostic(held.severity, &held.message, &held.hints);
    }
}
