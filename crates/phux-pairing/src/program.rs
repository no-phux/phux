//! The program `phux-edge`.
//!
//! What the command line asks of it is here, one file for each form, and what
//! each says is in `COMMANDS.md` of `phux-edge`. Without one of those it is the edge
//! of a server ([`phux_edge::process`]).

mod by_address;
mod mail;
mod pair;
mod probe;
mod revoke_satellite;
mod run;
mod sign_in;
mod words;

use std::ffi::OsString;
use std::process::ExitCode;

use serde_json::{Value, json};

use self::words::Words;
use crate::exit_codes::EXIT_USAGE;

/// Do what it was given behind the program's name.
pub fn main(words: impl IntoIterator<Item = OsString>) -> ExitCode {
    let given: Vec<OsString> = words.into_iter().collect();
    let Some((form, words)) = Words::of(&given).and_then(form) else {
        return phux_edge::process::main(given);
    };
    phux_edge::process::hide();
    let secrets = Secrets::taken();
    form(words, secrets).unwrap_or_else(|why| {
        error!("phux-edge: {why}");
        ExitCode::from(EXIT_USAGE)
    })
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
        ("pair", _) => pair::run,
        ("probe", _) => probe::run,
        ("run", "--ssh") => run::run,
        ("mail-to-hub", _) => mail::to_hub,
        ("joined", _) => mail::joined,
        ("start", _) => sign_in::starts,
        ("looks-again", "--ssh") => sign_in::looks_again,
        ("revoke-satellite", _) => revoke_satellite::run,
        _ => return None,
    };
    Some((form, words))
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

/// The answer of what did not work, as the command says it.
fn fails(code: &str, message: &str, hint: &str, exit: u8) -> ExitCode {
    outln!(
        "{}",
        json!({"error": {"code": code, "message": message, "hint": hint}})
    );
    ExitCode::from(exit)
}
