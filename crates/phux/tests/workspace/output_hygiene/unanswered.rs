/// A socket that accepts every connection and never writes a byte: the
/// field repro for a CLI that waited forever on `HELLO` (#2786).
fn silent_socket(dir: &std::path::Path) -> String {
    let path = dir.join("phux2.sock");
    let listener = std::os::unix::net::UnixListener::bind(&path).expect("bind silent socket");
    std::thread::spawn(move || {
        // Hold every accepted stream open, unread, until the test exits.
        let held: Vec<_> = listener.incoming().map_while(Result::ok).collect();
        drop(held);
    });
    path.to_str().expect("utf-8 temp path").to_owned()
}

#[test]
fn a_server_that_never_answers_times_out_with_exit_four() {
    let tmp = TempDir::new().expect("tempdir");
    let sock = &silent_socket(tmp.path());
    for args in [
        &["ls", "--socket", sock][..],
        &["ls", "--json", "--socket", sock],
        &["snapshot", "--json", "work", "--socket", sock],
        &["forward", "-L", "0:localhost:80", "--socket", sock],
    ] {
        let started = std::time::Instant::now();
        let (code, stdout, stderr) =
            Out::of(phux().env("PHUX_TIMEOUT", "1").args(args)).into_parts();
        let elapsed = started.elapsed();
        assert_eq!(code, 4, "{args:?}: stderr={stderr}");
        assert!(stdout.is_empty(), "{args:?}: {stdout:?}");
        assert!(
            elapsed < std::time::Duration::from_secs(8),
            "{args:?} took {elapsed:?}"
        );
        assert!(
            stderr.contains(sock.as_str()) && stderr.contains("did not answer within 1 s"),
            "{args:?}: the message names the socket and the deadline: {stderr}"
        );
        if args.contains(&"--json") {
            let doc: serde_json::Value =
                serde_json::from_str(stderr.trim()).expect("one JSON line");
            assert_eq!(doc["error"]["code"], "timeout", "{doc}");
            assert_eq!(doc["exit_code"], 4, "{doc}");
        }
    }
}

#[test]
fn an_invalid_timeout_is_a_usage_error() {
    let (code, stdout, stderr) =
        Out::of(phux().env("PHUX_TIMEOUT", "abc").args(["ls", "--json"])).into_parts();
    assert_eq!(code, 2, "{stderr}");
    assert!(stdout.is_empty(), "{stdout}");
    let doc: serde_json::Value = serde_json::from_str(stderr.trim()).expect("one JSON line");
    assert_eq!(doc["error"]["code"], "usage_error", "{doc}");
    assert!(stderr.contains("PHUX_TIMEOUT"), "{stderr}");
}

/// curl and wget have a limit for each try and each address, and those add up.
#[test]
fn a_look_for_an_update_ends_when_github_never_answers() {
    let tmp = TempDir::new().expect("tempdir");
    // Whoever takes this one for the way to GitHub connects and hears nothing.
    let silent = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let way = format!("http://{}", silent.local_addr().expect("address"));
    let looks = [
        &["channel"][..],
        &["channel", "--json"],
        &["update", "--check", "--channel", "next", "--json"],
    ];
    let looks = looks.map(|args| {
        let mut look = phux();
        look.env("HOME", tmp.path()).env("https_proxy", &way);
        look.args(args);
        std::thread::spawn(move || {
            let started = std::time::Instant::now();
            (args, Out::of(&mut look).into_parts(), started.elapsed())
        })
    });
    for look in looks {
        let (args, (code, stdout, stderr), took) = look.join().expect("a look");
        assert_eq!(code, 1, "{args:?}: {stderr}");
        assert!(stdout.is_empty(), "{args:?}: {stdout}");
        assert!(took < std::time::Duration::from_secs(20), "{args:?}: {took:?}");
        let version = concat!("installed is phux ", env!("CARGO_PKG_VERSION"));
        for said in ["within 10 seconds", version] {
            assert!(stderr.contains(said), "{args:?}: {stderr}");
        }
        // One from a release archive says the channel that it is for.
        let channels = ["stable", "next", "blood"].map(|name| format!("on the {name} channel"));
        let is_named = channels.iter().any(|said| stderr.contains(said));
        assert!(is_named, "{args:?}: {stderr}");
        if args.contains(&"--json") {
            let doc: serde_json::Value =
                serde_json::from_str(stderr.trim()).expect("one JSON line");
            assert_eq!(doc["error"]["code"], "update_fetch_failed", "{doc}");
        }
    }
}
