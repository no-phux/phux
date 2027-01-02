//! The program `phux-edge`.
//!
//! What the command line asks of it is here, one file for each form, and what
//! each says is in `COMMANDS.md` of `phux-edge`. Without one of those it is the edge
//! of a server ([`phux_edge::process`]).

mod by_address;
mod doctor;
mod enroll;
mod join;
mod mail;
mod may_forward;
mod pair;
mod policy;
mod probe;
mod relay;
mod renew;
mod revoke_satellite;
mod run;
mod settle;
mod share_link;
mod sign_in;
mod ticket;
mod web;
mod words;
mod workload;

use std::ffi::OsString;
use std::process::ExitCode;

use serde_json::{Value, json};

use self::words::Words;
use crate::commands::enroll::EnrollEvent;
use crate::commands::json_err::CliError;
use crate::exit_codes::EXIT_USAGE;

/// Do what it was given behind the program's name.
pub fn main(words: impl IntoIterator<Item = OsString>) -> ExitCode {
    let given: Vec<OsString> = words.into_iter().collect();
    let Some((form, words)) = Words::of(&given).and_then(form) else {
        return phux_edge::process::main(given);
    };
    phux_edge::process::hide();
    let _log = logs(&words);
    let secrets = Secrets::taken();
    form(words, secrets).unwrap_or_else(|why| {
        error!("phux-edge: {why}");
        ExitCode::from(EXIT_USAGE)
    })
}

/// Write down what happens, as phux does, for as long as this is kept. Not where
/// somebody may have a screen open, which a line on stderr would spoil.
fn logs(words: &Words) -> impl Sized + use<> {
    if matches!(
        words.first(),
        "doctor" | "pipe" | "sign-in" | "start" | "looks-again" | "joined"
    ) {
        return None;
    }
    phux_edge::telemetry::init_at_once()
        .inspect_err(|why| warn!("phux-edge has no log: {why}"))
        .ok()
}

/// One thing that a command line asks. An error is words that nobody can read,
/// and nothing was done then.
type Form = fn(Words, Secrets) -> Result<ExitCode, String>;

fn form(words: Words) -> Option<(Form, Words)> {
    let second = words.second();
    let form: Form = match (words.first(), second.as_str()) {
        ("pipe", "--quic" | "--ws" | "--ssh") => by_address::pipe,
        ("sign-in", "--ssh") => sign_in::over_ssh,
        ("sign-in", "--remote") => sign_in::adds,
        ("doctor", _) => doctor::run,
        ("enroll", _) => enroll::over_ssh,
        ("enroll-link", _) => enroll::with_a_link,
        ("join", _) => join::run,
        ("pair", _) => pair::run,
        ("probe", _) => probe::run,
        ("renew", _) => renew::run,
        ("run", "--ssh") => run::run,
        ("settle", _) => settle::run,
        ("ticket", _) => ticket::run,
        ("mail-to-hub", _) => mail::to_hub,
        ("joined", _) => mail::joined,
        ("start", _) => sign_in::starts,
        ("looks-again", "--ssh") => sign_in::looks_again,
        ("revoke-satellite", _) => revoke_satellite::run,
        ("share-link", _) => share_link::run,
        ("--version", _) => version,
        ("workload", _) => workload::run,
        ("policy", _) => policy::run,
        ("relay", _) => relay::run,
        ("web", _) => web::run,
        ("may-forward", _) => may_forward::run,
        _ => return None,
    };
    Some((form, words))
}

/// Which build it is, as phux says it.
fn version(words: Words, _: Secrets) -> Result<ExitCode, String> {
    words.end()?;
    outln!("phux-edge {}", phux_config::build_name::label());
    Ok(ExitCode::SUCCESS)
}

/// What nobody else may read, and no other program is given: it came in the
/// environment, and is out of it.
struct Secrets {
    /// The token for an address.
    token: Option<String>,
    /// A link from `phux pair`.
    code: Option<String>,
}

impl Secrets {
    fn taken() -> Self {
        Self {
            token: phux_edge::process::out_of_environment("PHUX_EDGE_TOKEN"),
            code: phux_edge::process::out_of_environment("PHUX_EDGE_CODE"),
        }
    }
}

/// The answer, which is the last line.
fn answers(answer: &Value) -> ExitCode {
    outln!("{answer}");
    ExitCode::SUCCESS
}

/// The same, with the words of the command.
fn refuses(why: &CliError, exit: u8) -> ExitCode {
    fails(why.code, &why.message, &why.remedy, exit)
}

/// The answer of what did not work, as the command says it.
fn fails(code: &str, message: &str, hint: &str, exit: u8) -> ExitCode {
    outln!(
        "{}",
        json!({"error": {"code": code, "message": message, "hint": hint}})
    );
    ExitCode::from(exit)
}

/// Tells the person what happens, if there is one, and keeps what has to be in the
/// answer.
struct Narrator {
    name: String,
    is_quiet: bool,
    warnings: Vec<String>,
}

impl Narrator {
    fn new(name: &str, is_quiet: bool) -> Self {
        Self {
            name: name.to_owned(),
            is_quiet,
            warnings: Vec::new(),
        }
    }

    fn says(&mut self, event: &EnrollEvent) {
        if event.is_warning() {
            self.warnings.push(event.describe());
        }
        if !self.is_quiet {
            event.report_progress(&self.name);
        }
    }
}
