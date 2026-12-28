//! What a verb says when the other computer does not answer, or refuses.

use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Duration;

use phux_client::attach::AttachError;
use phux_client_runtime::connection::{NO_SERVER, OLD_SERVER};
use phux_client_runtime::reconnect::is_refused_key_detail;

use super::{computer_of, linked};
use crate::commands::attach::bridge::Ending;
use crate::commands::attach::lost::Lost;
use crate::commands::json_err::{Refusal, codes};
use crate::commands::remote::{self, RemoteEntry};
use crate::commands::remote_target::{DEFAULT_QUIC_PORT, endpoint_port};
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
    let entry = remote::find(computer);
    not_had(computer, why_and_hint(entry.as_ref(), why), exit)
}

/// The refusal for a `computer` whose server hung up on this one's key. It was
/// good for the connection, and taken back before the welcome.
pub(crate) fn not_let_in(computer: &str) -> Refusal {
    let entry = remote::find(computer);
    not_had(computer, new_key(entry.as_ref()), EXIT_FAILURE)
}

fn not_had(computer: &str, (why, hint): (&str, String), exit: u8) -> Refusal {
    let message = format!("{}{why}", not_reached(computer));
    Refusal::new(codes::TRANSPORT, message, hint, exit)
}

/// What a person reads of `why`, and what they do about it.
fn why_and_hint<'a>(entry: Option<&RemoteEntry>, why: &'a str) -> (&'a str, String) {
    if !is_refused_key_detail(why) {
        return (why, repairs(entry));
    }
    new_key(entry)
}

fn new_key(entry: Option<&RemoteEntry>) -> (&'static str, String) {
    let hint = entry.map_or_else(|| repairs(None), RemoteEntry::new_key);
    (KEY_REFUSED, hint)
}

/// The server there says only that it refuses the key, and not why.
const KEY_REFUSED: &str =
    "it doesn't take this computer's key, which was taken back, has run out or was never right";

fn not_reached(computer: &str) -> String {
    format!("the computer '{computer}' is not reached: ")
}

/// Only the reason of what [`refused`] says, for a list that names the computer.
pub(crate) fn why_alone(computer: &str, said: String) -> String {
    let why = said.strip_prefix(&not_reached(computer)).map(str::to_owned);
    why.unwrap_or(said)
}

/// What a person does about it. The name of a computer here may be nothing to
/// ssh.
fn repairs(entry: Option<&RemoteEntry>) -> String {
    let Some(entry) = entry else {
        return "`phux host ls` lists the computers".to_owned();
    };
    let (computer, there) = (&entry.name, entry.ssh_destination());
    if entry.endpoint.starts_with("ssh://") {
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

    use super::{KEY_REFUSED, in_words, why_and_hint};
    use crate::commands::remote::RemoteEntry;

    /// A key that is refused needs a new one, however it came here. What is
    /// wrong with the way or with the host's certificate is another matter.
    #[test]
    fn a_refused_key_is_told_from_a_way_that_changed() {
        let by_link = RemoteEntry::of_test("box", "wss://box:8788", None);
        let by_ssh = RemoteEntry::of_test("box", "wss://box:8788", Some("me@box"));
        for refused in [
            "transport connect error: WebSocket handshake: HTTP error: 401 Unauthorized",
            "transport connect error: pairing token refused, or this device's certificate: x",
        ] {
            let (why, hint) = why_and_hint(Some(&by_link), refused);
            assert_eq!(why, KEY_REFUSED);
            assert!(hint.contains("phux host add box --code LINK"), "{hint}");
            let (why, hint) = why_and_hint(Some(&by_ssh), refused);
            assert_eq!(why, KEY_REFUSED);
            assert!(hint.contains("phux host renew box"), "{hint}");
        }
        for changed in [
            "transport connect error: dial 127.0.0.1:8401: Connection refused (os error 111)",
            "transport connect error: fingerprint mismatch (pinned ab401c, got cd403e)",
            "transport connect error: certificate authority changed",
        ] {
            let (why, hint) = why_and_hint(Some(&by_link), changed);
            assert_eq!(why, changed);
            assert!(
                hint.contains("checks the connection and repairs it"),
                "{hint}"
            );
        }
    }

    #[test]
    fn a_person_reads_what_ssh_said_and_no_more() {
        let words = |said: &str| in_words(&AttachError::Io(io::Error::other(said.to_owned())));
        let said = "ssh: connect to host box port 22: Connection refused";
        let closed = format!("stdio bridge closed (exit status: 255): {said}");
        assert_eq!(words(&closed), said);
        assert_eq!(words("No such file"), "No such file");
    }
}
