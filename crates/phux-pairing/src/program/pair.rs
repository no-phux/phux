//! `phux-edge pair`: the keys, stores, certificates and tickets of `phux pair`.
//! The words, the questions and the link are those of the command line, which
//! has the other end of the socket.
//!
//! A line of JSON comes, a line of JSON goes back, until the other end closes.
//! Tokens and links go over this socket alone: nothing of them is in an
//! argument, the environment, an output or a log.

use std::io::{self, BufRead, BufReader, Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::ExitCode;

use phux_config::machine_policy::{Feature, MachinePolicy, REMEDY};
use phux_core::block::{BlockKey, HostKey};
use phux_edge::workload::tickets::May;
use phux_edge::workload::{WorkloadPaths, tickets};
use serde::Deserialize;
use serde_json::{Value, json};

use super::Secrets;
use super::words::Words;

mod ends;
mod made;
mod shown;
#[cfg(test)]
mod tests;

/// No line that is meant is longer. One that is ends the program.
const LINE: u64 = 64 * 1024;

/// What is asked. It may have a token in it, so it is never printed.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Ask {
    Allowed(()),
    Store(Tokens),
    Addresses {
        names: bool,
    },
    Certificate {
        cert: Option<PathBuf>,
        /// Make one for these names if there is none.
        make_for: Option<Vec<String>>,
        covers: Vec<String>,
    },
    MayInBrowser(May),
    Ticket(Ticket),
    Mint(Mint),
    EndGuest(Named),
    List(Tokens),
    Prune {
        tokens: PathBuf,
        unused_for: u64,
    },
    Rotate {
        tokens: PathBuf,
        id: String,
        overlap: u32,
    },
    Revoke(Named),
    Claims(()),
    Answer {
        tokens: PathBuf,
        ticket: String,
        approve: bool,
    },
    Opens {
        url: String,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Tokens {
    tokens: PathBuf,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Named {
    tokens: PathBuf,
    id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ticket {
    tokens: PathBuf,
    guest: Option<Guest>,
    browser: bool,
    /// How many seconds what comes of it lasts, if not as long as usual.
    lasts: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Guest {
    host: HostKey,
    block: BlockKey,
    called: String,
    may: May,
    name: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mint {
    tokens: PathBuf,
    /// The bearer that this one takes the place of.
    replace: Option<String>,
    expires_in: Option<u32>,
    first_use_in: Option<u32>,
    /// The ticket that goes into the same link.
    ticket: Option<String>,
    /// That ticket is a guest's.
    guest: bool,
    confirm: bool,
}

/// Why it was not done, with a code for programs and what helps.
#[derive(Debug)]
struct No {
    code: &'static str,
    message: String,
    hint: &'static str,
}

impl No {
    fn to_json(&self) -> Value {
        json!({"error": {"code": self.code, "message": self.message, "hint": self.hint}})
    }
}

impl<E: std::error::Error> From<E> for No {
    fn from(why: E) -> Self {
        no(why.to_string())
    }
}

fn no(message: impl Into<String>) -> No {
    No {
        code: "cli_error",
        message: message.into(),
        hint: "",
    }
}

type Said = Result<Value, No>;

/// Where the records are, and what the administrator of this computer leaves.
struct Desk {
    paths: WorkloadPaths,
    policy: Box<dyn Fn() -> MachinePolicy>,
}

/// Answer what comes on descriptor 0, until nothing does.
pub(super) fn run(words: Words, _: Secrets) -> Result<ExitCode, String> {
    words.end()?;
    Ok(serve(phux_edge::process::near()?))
}

fn serve(near: UnixStream) -> ExitCode {
    let desk = Desk {
        paths: WorkloadPaths::from_env(),
        policy: Box::new(MachinePolicy::read),
    };
    // Why it ends would be on the terminal of the person, and may have a token in it.
    desk.answers(near)
        .map_or(ExitCode::FAILURE, |()| ExitCode::SUCCESS)
}

impl Desk {
    fn answers(&self, near: UnixStream) -> io::Result<()> {
        let mut out = near.try_clone()?;
        let mut lines = BufReader::new(near);
        while let Some(line) = next(&mut lines)? {
            let ask = serde_json::from_slice(&line).map_err(|_| io::ErrorKind::InvalidData)?;
            let said = self.does(ask).unwrap_or_else(|why| why.to_json());
            out.write_all(format!("{said}\n").as_bytes())?;
        }
        Ok(())
    }

    fn does(&self, ask: Ask) -> Said {
        match ask {
            Ask::Allowed(()) => self.allowed().map(|()| json!({})),
            Ask::Store(at) => shown::store(&at.tokens),
            Ask::Addresses { names } => Ok(shown::addresses(names)),
            Ask::Certificate {
                cert,
                make_for,
                covers,
            } => Ok(self.certificate(cert, make_for.as_deref(), &covers)),
            Ask::MayInBrowser(may) => {
                tickets::may_in_browser(&self.paths.registry, may)?;
                Ok(json!({}))
            }
            Ask::Ticket(ticket) => self.ticket(&ticket),
            Ask::Mint(mint) => self.mint(&mint),
            Ask::EndGuest(one) => {
                let newly = tickets::end_guest(&self.paths.registry, &one.tokens, &one.id)?;
                Ok(json!({ "newly": newly }))
            }
            Ask::List(at) => self.list(&at.tokens),
            Ask::Prune { tokens, unused_for } => ends::prune(&tokens, unused_for),
            Ask::Rotate {
                tokens,
                id,
                overlap,
            } => self.rotate(&tokens, &id, overlap),
            Ask::Revoke(one) => self.revoke(&one.tokens, &one.id),
            Ask::Claims(()) => self.claims(),
            Ask::Answer {
                tokens,
                ticket,
                approve,
            } => self.answer(&tokens, &ticket, approve),
            Ask::Opens { url } => Ok(shown::opens(&url)),
        }
    }

    /// Asked anew each time: the command line may ask, and what gives somebody
    /// a way in does not count on that it did.
    fn allowed(&self) -> Result<(), No> {
        let refused = (self.policy)().refusal(Feature::Pairing);
        refused.map_or(Ok(()), |message| {
            Err(No {
                code: "permission_denied",
                message,
                hint: REMEDY,
            })
        })
    }

    fn tickets(&self) -> PathBuf {
        tickets::tickets_path(&self.paths.registry)
    }
}

/// The next whole line. What the end cuts short was not meant.
fn next(lines: &mut impl BufRead) -> io::Result<Option<Vec<u8>>> {
    let mut line = Vec::new();
    lines.take(LINE).read_until(b'\n', &mut line)?;
    match line.pop() {
        None => Ok(None),
        Some(b'\n') => Ok(Some(line)),
        Some(_) => Err(io::ErrorKind::UnexpectedEof.into()),
    }
}
