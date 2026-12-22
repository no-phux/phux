//! Upgrade handling against legacy keepers.

use super::*;

#[test]
fn versioned_errors_and_a_used_upgrade_budget_never_trigger_a_probe() {
    let dir = tempfile::tempdir().unwrap();
    let client = Local {
        endpoint: Endpoint::new(dir.path(), dir.path()),
        launcher: None,
    };
    for (keeper, allow_upgrade) in [(Some(BUILD.to_owned()), true), (None, false)] {
        let (stream, mut peer) = UnixStream::pair().unwrap();
        let fault = Response::Fault(Fault::BadRequest {
            message: "invalid payload".into(),
            keeper,
        });
        let reply = serde_json::to_string(&fault).unwrap() + "\n";
        std::io::Write::write_all(&mut peer, reply.as_bytes()).unwrap();
        let line = encode_request(Request::List(ListFilter {
            repo: None,
            archived: false,
        }))
        .unwrap();
        // The endpoint has no listener. Any compatibility probe would fail,
        // rather than returning this unchanged parser error.
        let response = client.compatible_exchange(&stream, &line, allow_upgrade, prompt());
        assert!(
            matches!(response, Err(Failed::Other(Error::Keeper(message))) if message == "invalid payload")
        );
    }
}

type Tested = Result<(), Box<dyn std::error::Error + Send + Sync>>;

/// A keeper from before the fix: it says it is stale, then its socket still
/// takes one more connection, which it closes unread as it exits.
fn dying_keeper(endpoint: Endpoint) -> std::io::Result<std::thread::JoinHandle<Tested>> {
    let listener = std::os::unix::net::UnixListener::bind(&endpoint.socket)?;
    Ok(std::thread::spawn(move || {
        let (stream, _) = listener.accept()?;
        BufReader::new(&stream).read_line(&mut String::new())?;
        let stale = Response::Fault(Fault::Stale {
            keeper: "old".into(),
        });
        let reply = serde_json::to_string(&stale)? + "\n";
        (&stream).write_all(reply.as_bytes())?;
        drop(listener.accept()?);
        std::fs::remove_file(&endpoint.socket)?;
        drop(listener);
        crate::service::run_keeper(&endpoint, Duration::from_millis(300))?;
        Ok(())
    }))
}

/// The first request after a version change meets the old keeper twice: once to
/// hear it is leaving, once more as it goes. It is stored once, by the new one.
#[test]
fn a_stale_keepers_last_connection_costs_the_caller_nothing() -> Tested {
    let dir = tempfile::tempdir()?;
    let endpoint = Endpoint::new(dir.path(), dir.path());
    let keeper = dying_keeper(endpoint.clone())?;
    // The new keeper is the thread above; what is started here does nothing.
    let launcher = Launcher {
        program: "true".into(),
        args: Vec::new(),
        log: None,
    };
    let client = Client::new(endpoint, Some(launcher));
    client.add(AddObjective {
        repo: "r".into(),
        title: "once".into(),
        description: String::new(),
        operation_id: crate::id::OperationId::generate()?,
        actor: "tester".into(),
    })?;
    let listed = client.list(ListFilter {
        repo: None,
        archived: false,
    })?;
    assert_eq!(listed.len(), 1);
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
    let listed = Client::new(endpoint, None).open_runs();
    assert!(matches!(listed, Err(Error::Keeper(_))), "{listed:?}");
    keeper.join().map_err(|_| "the keeper panicked")??;
    Ok(())
}
