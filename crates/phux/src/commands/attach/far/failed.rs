//! What a verb says when the other computer does not answer, or refuses.

use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Duration;

use phux_client::attach::AttachError;
use phux_client_runtime::connection::{NO_SERVER, OLD_SERVER};

use super::{computer_of, linked};
use crate::commands::attach::bridge::Ending;
use crate::commands::attach::lost::Lost;
use crate::commands::json_err::{Refusal, codes};
use crate::commands::remote;
use crate::commands::remote_target::{DEFAULT_QUIC_PORT, endpoint_port};
#[cfg(feature = "line2")]
use crate::exit_codes::EXIT_FAILURE;

/// The computer that can't be reached any more, and why. The verb sees only
/// its own connection close, and that a moment earlier.
static LOST: (Mutex<Option<(String, String)>>, Condvar) = (Mutex::new(None), Condvar::new());

/// How long [`failed`] waits for [`LOST`].
const WHY_TAKES: Duration = Duration::from_millis(500);

/// The way to `computer` is over for good. Whoever used it hears why from
/// [`failed`] or [`given_up`].
pub(super) fn lost(computer: &str, ending: Ending) {
    let why = match ending {
        Ending::NeverAttached(why) | Ending::Over(Lost::Refused(why)) => in_words(&why),
        Ending::Over(Lost::HostKey(why) | Lost::SignIn(why)) => why,
        // Only who waits by a clock or a socket file has the others.
        Ending::Over(_) => return,
    };
    *LOST.0.lock().unwrap_or_else(PoisonError::into_inner) = Some((computer.to_owned(), why));
    LOST.1.notify_all();
}

/// Why the way at `socket` comes back no more, when it does not.
#[cfg(feature = "line2")]
pub(crate) fn given_up(socket: &Path) -> Option<Refusal> {
    let computer = super::asked_at(socket)?;
    let mut lost = LOST.0.lock().unwrap_or_else(PoisonError::into_inner);
    let (_, why) = lost.take_if(|lost| lost.0 == computer)?;
    drop(lost);
    Some(refused(&computer, &why, EXIT_FAILURE))
}

/// The last try that failed, by the socket of its way, and why.
static LAST: Mutex<Option<(PathBuf, String)>> = Mutex::new(None);

/// Another connection over the way at `socket` could not be had. The next may.
pub(in crate::commands::attach) fn tried(socket: &Path, why: &AttachError) {
    let last = Some((socket.to_owned(), in_words(why)));
    *LAST.lock().unwrap_or_else(PoisonError::into_inner) = last;
}

/// What the last try over the way at `socket` failed of, for who waits.
#[cfg(feature = "line2")]
pub(crate) fn last_try(socket: &Path) -> Option<String> {
    let computer = super::asked_at(socket)?;
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    let (_, why) = last.take_if(|(at, _)| at == socket)?;
    drop(last);
    Some(refused(&computer, &why, EXIT_FAILURE).err.message)
}

/// The refusal for a `computer` that did not answer, or no longer does.
pub(crate) fn failed(computer: &str, why: &AttachError) -> Refusal {
    let exit = crate::exit_codes::transport_exit(why);
    if is_none_here(why) && linked(computer).is_some() {
        return Refusal::new(
            codes::NO_SERVER,
            format!("the phux server here is the way to '{computer}', and none runs"),
            "`phux server --ensure` starts one",
            exit,
        );
    }
    // It is reached: it answered.
    if let AttachError::Refused(said) | AttachError::WrongResourceKind(said) = why {
        return Refusal::new(
            codes::TRANSPORT,
            format!("the computer '{computer}' refused the request: {said}"),
            format!("`phux resource show {computer}/@N` says what a target there is"),
            exit,
        );
    }
    let other =
        |lost: &mut Option<(String, String)>| !matches!(lost, Some((name, _)) if name == computer);
    let mut lost = LOST.0.lock().unwrap_or_else(PoisonError::into_inner);
    if computer_of(|_| true).is_some() {
        lost = LOST
            .1
            .wait_timeout_while(lost, WHY_TAKES, other)
            .unwrap_or_else(PoisonError::into_inner)
            .0;
    }
    let known = lost.take_if(|lost| lost.0 == computer);
    drop(lost);
    let said = known.map_or_else(|| in_words(why), |(_, why)| why);
    // ssh ends with one code for all, and only says that nobody answered.
    let exit = exit.max(crate::exit_codes::ssh_exit(&said));
    refused(computer, &said, exit)
}

/// Whether nobody listens on a socket of this computer.
fn is_none_here(why: &AttachError) -> bool {
    use std::io::ErrorKind::{ConnectionRefused, NotFound};
    matches!(why, AttachError::Io(why) if matches!(why.kind(), NotFound | ConnectionRefused))
}

/// Why, for a person. When ssh said something, that is all there is to say.
fn in_words(why: &AttachError) -> String {
    let AttachError::Io(why) = why else {
        return why.to_string();
    };
    let why = why.to_string();
    let of_ssh = why.strip_prefix("stdio bridge closed (");
    let of_ssh = of_ssh.and_then(|rest| rest.split_once("): "));
    of_ssh.map_or_else(|| why.clone(), |(_, said)| said.to_owned())
}

/// Nobody answers there, by what the bridge said: `why`.
pub(in crate::commands::attach) fn none_runs(computer: &str, why: &str) -> String {
    if why.contains(OLD_SERVER) {
        return format!(
            "no phux server runs on '{computer}' but its 1.x one, whose programs go on in it"
        );
    }
    format!("no phux server runs on '{computer}'")
}

pub(super) fn refused(computer: &str, why: &str, exit: u8) -> Refusal {
    if why.contains(NO_SERVER) {
        // The server here starts nothing on the computers it has linked.
        let hint = if linked(computer).is_some() {
            format!("`phux server` on '{computer}' starts it")
        } else {
            format!("`phux attach {computer}` starts it")
        };
        return Refusal::new(codes::NO_SERVER, none_runs(computer, why), hint, exit);
    }
    Refusal::new(
        codes::TRANSPORT,
        format!("{}{why}", not_reached(computer)),
        repairs(computer),
        exit,
    )
}

fn not_reached(computer: &str) -> String {
    format!("the computer '{computer}' is not reached: ")
}

/// Only the reason of what [`refused`] says, for a list that names the computer.
#[cfg(feature = "line2")]
pub(crate) fn why_alone(computer: &str, said: String) -> String {
    let why = said.strip_prefix(&not_reached(computer)).map(str::to_owned);
    why.unwrap_or(said)
}

/// What a person does about it. The name of a computer here may be nothing to
/// ssh.
fn repairs(computer: &str) -> String {
    let Some(entry) = remote::find(computer) else {
        return "`phux host ls` lists the computers".to_owned();
    };
    let is_ssh = entry.endpoint.starts_with("ssh://");
    let there = entry.ssh_destination();
    let there = entry.ssh.unwrap_or(there);
    if is_ssh {
        format!("`ssh {there}` shows whether it answers; `phux host ls` lists it")
    } else {
        let port = endpoint_port(&entry.endpoint)
            .filter(|port| entry.endpoint.starts_with("quic://") && *port != DEFAULT_QUIC_PORT)
            .map_or_else(String::new, |port| format!(" --quic-port {port}"));
        format!(
            "`phux host add {there} --name {computer}{port}` checks the connection and repairs it"
        )
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use phux_client::attach::AttachError;

    use super::in_words;

    #[test]
    fn a_person_reads_what_ssh_said_and_no_more() {
        let words = |said: &str| in_words(&AttachError::Io(io::Error::other(said.to_owned())));
        let said = "ssh: connect to host box port 22: Connection refused";
        let closed = format!("stdio bridge closed (exit status: 255): {said}");
        assert_eq!(words(&closed), said);
        assert_eq!(words("No such file"), "No such file");
    }
}
