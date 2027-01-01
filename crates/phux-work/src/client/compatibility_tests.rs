//! Upgrade handling against legacy keepers.

use super::*;
use crate::{ClaimFilter, ReadMail, SendMail};
use std::io::{BufRead as _, BufReader, Write as _};

#[test]
fn a_versioned_error_never_triggers_a_probe() {
    let dir = tempfile::tempdir().unwrap();
    let client = Local {
        endpoint: Endpoint::new(dir.path(), dir.path()),
        launcher: None,
    };
    let (stream, mut peer) = UnixStream::pair().unwrap();
    let fault = Response::Fault(Fault::BadRequest {
        message: "invalid payload".into(),
        keeper: Some(BUILD.to_owned()),
    });
    let reply = serde_json::to_string(&fault).unwrap() + "\n";
    std::io::Write::write_all(&mut peer, reply.as_bytes()).unwrap();
    let line = encode_request(&Request::Claims(ClaimFilter::default())).unwrap();
    // The endpoint has no listener. Any compatibility probe would fail,
    // rather than returning this unchanged parser error.
    let response = client.compatible_exchange(&stream, &line, prompt());
    assert!(
        matches!(response, Err(Failed::Other(Error::Keeper(message))) if message == "invalid payload")
    );
}

thread_local! {
    /// What happens to the socket after each connection this thread makes.
    static SOCKET: std::cell::Cell<&'static [Socket]> = const { std::cell::Cell::new(&[]) };
}

#[derive(Clone, Copy)]
enum Socket {
    Stays,
    /// Its recorded time changes, as when a keeper sets its permissions.
    Changes,
    Goes,
}

/// A connection was made, and nothing is sent on it yet.
pub(super) fn connected(socket: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt as _;
    let Some((now, later)) = SOCKET.get().split_first() else {
        return;
    };
    SOCKET.set(later);
    let done = match now {
        Socket::Stays => Ok(()),
        Socket::Changes => std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o600)),
        Socket::Goes => std::fs::remove_file(socket),
    };
    assert!(done.is_ok(), "{done:?}");
}

type Tested = Result<(), Box<dyn std::error::Error + Send + Sync>>;

/// A keeper from before the fix: it says it is stale, then its socket still
/// takes one more connection, which it closes unread as it exits. With
/// `socket_goes` the caller removes the socket on that connection. The new keeper
/// stays until [`send_away`]: on a busy machine a caller can take long to come.
fn dying_keeper(
    endpoint: Endpoint,
    socket_goes: bool,
) -> std::io::Result<std::thread::JoinHandle<Tested>> {
    let listener = std::os::unix::net::UnixListener::bind(&endpoint.socket)?;
    Ok(std::thread::spawn(move || {
        let (stream, _) = listener.accept()?;
        BufReader::new(&stream).read_line(&mut String::new())?;
        let stale = Response::Fault(Fault::Stale {
            keeper: "old".into(),
        });
        let reply = serde_json::to_string(&stale)? + "\n";
        (&stream).write_all(reply.as_bytes())?;
        let (last, _) = listener.accept()?;
        if socket_goes {
            // Waits until the caller hangs up, and so until the socket is gone.
            // The caller can't know whom it reached, so it asks for nothing.
            let mut asked = String::new();
            BufReader::new(&last).read_line(&mut asked)?;
            assert_eq!(asked, "");
        }
        drop(last);
        if !socket_goes {
            std::fs::remove_file(&endpoint.socket)?;
        }
        drop(listener);
        crate::service::run_keeper(&endpoint, Duration::from_secs(60), &|| Ok(Vec::new()))?;
        Ok(())
    }))
}

/// Make a keeper leave, as a caller of another build does.
fn send_away(endpoint: &Endpoint) -> Tested {
    let mut stream = UnixStream::connect(&endpoint.socket)?;
    stream.write_all(b"{\"build\":\"another\"}\n")?;
    BufReader::new(&stream).read_line(&mut String::new())?;
    Ok(())
}

/// The first request after a version change meets the old keeper twice: once to
/// hear it is leaving, once more as it goes. It is stored once, by the new one.
#[test]
fn a_stale_keepers_last_connection_costs_the_caller_nothing() -> Tested {
    stored_once_by_the_new_keeper(&[])
}

/// The same when the old keeper removes its socket just as the caller connects:
/// the file can no longer say whether this is the old keeper or the new one.
#[test]
fn a_request_is_not_sent_to_a_keeper_whose_socket_just_went() -> Tested {
    stored_once_by_the_new_keeper(&[Socket::Stays, Socket::Goes])
}

/// And when the caller did not know the old keeper's socket for certain either.
#[test]
fn nor_when_the_leaving_keepers_socket_was_never_known() -> Tested {
    stored_once_by_the_new_keeper(&[Socket::Changes, Socket::Goes])
}

/// Send one message, and find it once.
fn stored_once(client: &Client) -> Tested {
    client.send_mail(SendMail {
        thread: "tests".into(),
        from: "tester".into(),
        to: vec!["@7".into()],
        body: "once".into(),
        operation_id: crate::id::OperationId::generate()?,
    })?;
    let mail = client.read_mail(ReadMail {
        reader: "@7".into(),
        thread: None,
        all: true,
        mark_read: false,
        limit: 0,
    })?;
    assert_eq!(mail.len(), 1);
    Ok(())
}

fn stored_once_by_the_new_keeper(socket: &'static [Socket]) -> Tested {
    SOCKET.set(socket);
    let dir = tempfile::tempdir()?;
    let endpoint = Endpoint::new(dir.path(), dir.path());
    let keeper = dying_keeper(endpoint.clone(), !socket.is_empty())?;
    // The new keeper is the thread above; what is started here does nothing.
    let launcher = Launcher {
        program: "true".into(),
        args: Vec::new(),
        log: None,
    };
    let client = Client::new(endpoint.clone(), Some(launcher));
    stored_once(&client)?;
    send_away(&endpoint)?;
    keeper.join().map_err(|_| "the keeper panicked")?
}

/// A keeper that never said it was leaving may have done what it was asked, so
/// its silence is still an error.
#[test]
fn any_other_keepers_silence_is_still_an_error() -> Tested {
    let dir = tempfile::tempdir()?;
    let endpoint = Endpoint::new(dir.path(), dir.path());
    let listener = std::os::unix::net::UnixListener::bind(&endpoint.socket)?;
    let keeper = std::thread::spawn(move || listener.accept().map(drop));
    let listed = Client::new(endpoint, None).claims(ClaimFilter::default());
    assert!(matches!(listed, Err(Error::Keeper(_))), "{listed:?}");
    keeper.join().map_err(|_| "the keeper panicked")??;
    Ok(())
}

/// Two phux versions in use at once: each sends the other's keeper away, so one
/// call can meet several in a row. None of them did anything, so it goes on
/// until this build's keeper answers, and the write is stored once.
#[test]
fn a_call_outlasts_several_keepers_of_another_build() -> Tested {
    let dir = tempfile::tempdir()?;
    let endpoint = Endpoint::new(dir.path(), dir.path());
    let keepers = other_builds(endpoint.clone(), Some(6))?;
    let client = Client::new(endpoint.clone(), None);
    stored_once(&client)?;
    send_away(&endpoint)?;
    keepers.join().map_err(|_| "the keeper panicked")?
}

/// When it has to give up it says that nothing was written, and by whom it was
/// turned away. "May have committed" would have people look for a write that
/// cannot exist.
#[test]
fn giving_up_on_another_build_says_nothing_was_written() -> Tested {
    let dir = tempfile::tempdir()?;
    let endpoint = Endpoint::new(dir.path(), dir.path());
    let _keepers = other_builds(endpoint.clone(), None)?;
    let failed = Client::new(endpoint, None).claims(ClaimFilter::default());
    let Err(error) = failed else {
        return Err("no keeper of this build ever ran".into());
    };
    assert!(!error.write_outcome_unknown(), "{error}");
    let said = error.to_string();
    assert!(said.contains("nothing was written"), "{said}");
    assert!(said.contains("0.0.1/keeper-1"), "{said}");
    Ok(())
}

/// Keepers of another build that turn away `count` calls, all of them without
/// one, and then this build's keeper on the same store, until [`send_away`].
fn other_builds(
    endpoint: Endpoint,
    count: Option<usize>,
) -> std::io::Result<std::thread::JoinHandle<Tested>> {
    let listener = std::os::unix::net::UnixListener::bind(&endpoint.socket)?;
    Ok(std::thread::spawn(move || {
        for _ in 0..count.unwrap_or(usize::MAX) {
            let (stream, _) = listener.accept()?;
            BufReader::new(&stream).read_line(&mut String::new())?;
            let stale = Response::Fault(Fault::Stale {
                keeper: "0.0.1/keeper-1".into(),
            });
            (&stream).write_all((serde_json::to_string(&stale)? + "\n").as_bytes())?;
        }
        drop(listener);
        crate::service::run_keeper(&endpoint, Duration::from_secs(60), &|| Ok(Vec::new()))?;
        Ok(())
    }))
}

/// A keeper sent away by another build first carries out what its own build has
/// waiting. Otherwise two versions in use at once hardly get anything done.
#[test]
fn a_leaving_keeper_carries_out_what_its_own_build_has_waiting() -> Tested {
    let dir = tempfile::tempdir()?;
    let endpoint = Endpoint::new(dir.path(), dir.path());
    let serving = endpoint.clone();
    let keeper = std::thread::spawn(move || {
        crate::service::run_keeper(&serving, Duration::from_secs(60), &|| Ok(Vec::new())).map(drop)
    });
    // Accepted first, and read until its line is there: the next one waits.
    let mut other = connect_when_up(&endpoint)?;
    let mut own = connect_when_up(&endpoint)?;
    own.write_all(encode_request(&Request::Claims(ClaimFilter::default()))?.as_bytes())?;
    other.write_all(b"{\"build\":\"another\",\"request\":{\"op\":\"claims\"}}\n")?;
    let mut answer = String::new();
    BufReader::new(&own).read_line(&mut answer)?;
    let answer: Response = serde_json::from_str(&answer)?;
    assert!(matches!(answer, Response::Claims(_)), "{answer:?}");
    let mut told = String::new();
    BufReader::new(&other).read_line(&mut told)?;
    assert!(told.contains("stale"), "{told}");
    Ok(keeper.join().map_err(|_| "the keeper panicked")??)
}

/// A caller can connect and then be held up on a busy machine. A leaving keeper
/// can't wait for its request. It is told to ask again, even when it sends only
/// after that, and never that its write may have happened.
#[test]
fn a_caller_too_slow_for_a_leaving_keeper_is_told_to_ask_again() -> Tested {
    let dir = tempfile::tempdir()?;
    let endpoint = Endpoint::new(dir.path(), dir.path());
    let serving = endpoint.clone();
    let keeper = std::thread::spawn(move || {
        crate::service::run_keeper(&serving, Duration::from_secs(60), &|| Ok(Vec::new())).map(drop)
    });
    let mut other = connect_when_up(&endpoint)?;
    let silent = connect_when_up(&endpoint)?;
    let mut halfway = connect_when_up(&endpoint)?;
    let line = encode_request(&Request::Claims(ClaimFilter::default()))?;
    let (start, rest) = line.as_bytes().split_at(10);
    halfway.write_all(start)?;
    other.write_all(b"{\"build\":\"another\",\"request\":{\"op\":\"claims\"}}\n")?;
    keeper.join().map_err(|_| "the keeper panicked")??;
    for (stream, line) in [
        (&silent, line.as_str()),
        (&halfway, std::str::from_utf8(rest)?),
    ] {
        let answer = exchange(stream, line, prompt());
        assert!(
            matches!(
                answer,
                Err(Failed::Stale(_)) | Ok(Response::Fault(Fault::Stale { .. }))
            ),
            "{answer:?}"
        );
    }
    Ok(())
}

/// Two callers that wait equally long stay in step, and each keeps sending the
/// other's keeper away until both give up.
#[test]
fn callers_do_not_pause_in_step() {
    let pauses: std::collections::BTreeSet<_> = (0..50).map(|_| part_of(PAUSE_CAP)).collect();
    assert!(pauses.len() > 25, "{pauses:?}");
    assert!(pauses.iter().all(|pause| *pause <= PAUSE_CAP));
}

fn connect_when_up(endpoint: &Endpoint) -> std::io::Result<UnixStream> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match UnixStream::connect(&endpoint.socket) {
            Err(err) if Instant::now() > deadline => return Err(err),
            Err(_) => std::thread::sleep(Duration::from_millis(5)),
            connected => return connected,
        }
    }
}
