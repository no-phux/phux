use super::*;

fn parse(args: &[&str]) -> Result<Options, String> {
    Options::parse(args.iter().map(|s| (*s).to_owned()))
}

#[test]
fn parses_every_flag() {
    let options = parse(&[
        "--socket",
        "/tmp/s",
        "--session",
        "work",
        "--phux",
        "/bin/phux",
        "--phone",
    ])
    .expect("valid flags");
    assert_eq!(options.socket, Some(PathBuf::from("/tmp/s")));
    assert_eq!(options.session.as_deref(), Some("work"));
    assert_eq!(options.phux, Some(PathBuf::from("/bin/phux")));
    assert!(options.phone);
    assert!(!parse(&[]).expect("no flags").phone);
}

#[test]
fn ignores_the_finder_serial_number() {
    assert!(parse(&["-psn_0_12345"]).is_ok());
}

#[test]
fn keeps_the_link_a_desktop_entry_passes() {
    let link = "phux://connect?quic=quic://mini:8788#token=private-bearer";
    let options = parse(&["--phone", link]).expect("a link");
    assert_eq!(options.links, [crate::machines::Secret(link.to_owned())]);
    assert!(!format!("{options:?}").contains("private-bearer"));
    assert!(parse(&["work"]).is_err(), "a bare word is no link");
}

/// `--check-applescript` scripts the app against a temp server only, and
/// writes a new report.
#[test]
fn checks_applescript_only_against_a_named_server() {
    let report = std::env::temp_dir().join(format!("phux-check-{}.json", std::process::id()));
    let report = report.display().to_string();
    let checked = parse(&["--socket", "/tmp/s", "--check-applescript", &report]);
    if cfg!(target_os = "macos") {
        let options = checked.expect("a check");
        assert_eq!(options.check_applescript, Some(PathBuf::from(&report)));
    } else {
        assert!(checked.is_err(), "macOS only");
    }
    assert!(
        parse(&["--check-applescript", &report]).is_err(),
        "needs --socket"
    );
    let relative = parse(&["--socket", "/tmp/s", "--check-applescript", "r.json"]);
    assert!(relative.is_err());
    let here = std::env::temp_dir().display().to_string();
    let existing = parse(&["--socket", "/tmp/s", "--check-applescript", &here]);
    assert!(existing.is_err(), "never overwrites");
}

#[test]
fn refuses_unknown_and_empty_values() {
    assert!(parse(&["--nope"]).is_err());
    assert!(parse(&["--socket"]).is_err());
    assert!(parse(&["--socket", ""]).is_err());
}

fn launch(socket: Option<&str>, phux: Option<&str>) -> Resolved {
    Resolved {
        socket: socket.map_or_else(|| Err("not yet".to_owned()), |s| Ok(s.into())),
        session: None,
        phux: phux.map(PathBuf::from),
        aimed: false,
        leftover: false,
        pinned: socket.map(PathBuf::from),
        named_phux: phux.filter(|_| socket.is_some()).map(PathBuf::from),
        embedded: false,
    }
}

#[test]
fn a_named_socket_is_left_alone_unless_a_cli_came_with_it() {
    assert!(launch(None, None).can_ensure());
    assert!(!launch(Some("/tmp/s"), None).can_ensure());
    assert!(launch(Some("/tmp/s"), Some("/bin/phux")).can_ensure());
}

#[test]
fn only_a_window_that_needs_the_cli_misses_it() {
    assert!(launch(None, None).missing_cli());
    assert!(!launch(None, Some("/bin/phux")).missing_cli());
    assert!(!launch(Some("/tmp/s"), None).missing_cli());
}

#[cfg(unix)]
#[test]
fn ensure_passes_a_named_socket_to_every_call() {
    let dir = std::env::temp_dir().join(format!("phux-rune-ensure-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let phux = dir.join("phux");
    crate::test_support::script(
        &phux,
        "#!/bin/sh\n[ \"$1\" = --socket ] || exit 9\nprintf '{\"socket\":\"%s\"}' \"$2\"\n",
    );
    let found = ensure_server(&phux, Some(Path::new("/tmp/named"))).expect("ensured");
    assert_eq!(found, (PathBuf::from("/tmp/named"), false));
    assert!(ensure_server(&phux, None).is_err());
}

#[cfg(unix)]
#[test]
fn ensure_asks_for_no_seed_and_falls_back_on_an_older_cli() {
    let dir = std::env::temp_dir().join(format!("phux-rune-seed-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let log = dir.join("calls");
    let phux = dir.join("phux");
    // An older CLI: `--no-seed` is an unknown argument; `status` answers.
    crate::test_support::script(
        &phux,
        &format!(
            "#!/bin/sh\necho \"$*\" >> {log}\ncase \"$*\" in\n*--no-seed*) echo \"error: unexpected argument '--no-seed' found\" >&2; exit 2;;\n*status*) printf '{{\"socket\":\"/tmp/s\"}}';;\nesac\n",
            log = log.display()
        ),
    );
    let found = ensure_server(&phux, Some(Path::new("/tmp/s"))).expect("ensured");
    assert_eq!(found, (PathBuf::from("/tmp/s"), false));
    let calls = std::fs::read_to_string(&log).unwrap();
    let lines: Vec<&str> = calls.lines().collect();
    assert_eq!(lines[0], "--socket /tmp/s server --ensure --no-seed");
    assert_eq!(lines[1], "--socket /tmp/s server --ensure");
    let _ = std::fs::remove_dir_all(&dir);
}

/// What `phux status --json` of 2.0 says, with and without a 1.x server.
#[cfg(unix)]
#[test]
fn a_1x_server_beside_a_2_0_one_is_taken_instead() {
    let dir = std::env::temp_dir().join(format!("phux-rune-leftover-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let phux = dir.join("phux");
    for (old, found) in [
        (
            r#"{"socket":"/run/phux.sock","pid":7,"panes":3,"sessions":1}"#,
            "/run/phux.sock",
        ),
        (
            r#"{"socket":"/run/phux.sock","pid":7,"panes":null,"sessions":null}"#,
            "/run/phux.sock",
        ),
        (
            r#"{"socket":"/run/phux.sock","pid":7,"panes":0,"sessions":0}"#,
            "/run/phux2.sock",
        ),
        ("null", "/run/phux2.sock"),
    ] {
        let said = format!(r#"{{"socket":"/run/phux2.sock","old_server":{old}}}"#);
        crate::test_support::script(&phux, &format!("#!/bin/sh\necho '{said}'\n"));
        let mut asked = launch(None, None);
        asked.named_phux = Some(phux.clone());
        let answer = asked.ensured();
        assert_eq!(answer.socket, Ok(PathBuf::from(found)));
        assert_eq!(answer.leftover, found == "/run/phux.sock");
        let named = ensure_server(&phux, Some(Path::new("/run/phux2.sock")));
        assert_eq!(named, Ok((PathBuf::from("/run/phux2.sock"), false)));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn a_failed_ensure_keeps_aiming_at_the_named_socket() {
    let dir = std::env::temp_dir().join(format!("phux-rune-pinned-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (phux, log) = (dir.join("phux"), dir.join("log"));
    crate::test_support::script(
        &phux,
        &format!("#!/bin/sh\necho \"$1\" >> {}\nexit 1\n", log.display()),
    );
    let named = launch(Some("/tmp/named"), phux.to_str());
    let failed = named.ensured();
    assert!(failed.socket.is_err());
    // The retry a window makes after that failure.
    assert!(failed.ensured().socket.is_err());
    let calls = std::fs::read_to_string(&log).unwrap();
    assert_eq!(calls, "--socket\n--socket\n");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[cfg(unix)]
#[test]
fn a_failed_install_says_why_in_the_installer_s_last_words() {
    assert_eq!(run_installer("exit 0"), Ok(()));
    let why = "printf 'phux: info: fetching\\nphux: error: no release\\n\\n' >&2; exit 1";
    assert_eq!(run_installer(why), Err("no release".to_owned()));
    assert!(run_installer("exit 3").expect_err("fails").contains('3'));
}

#[cfg(unix)]
#[test]
fn run_returns_stdout_and_reports_stderr() {
    let sh = Path::new("/bin/sh");
    assert_eq!(run(sh, &["-c", "printf ok"]).expect("runs"), b"ok");
    let error = run(sh, &["-c", "echo nope >&2; exit 3"]).expect_err("fails");
    assert!(error.contains("nope"), "{error}");
}

#[cfg(unix)]
#[test]
fn endless_output_fails_instead_of_filling_memory() {
    let error = run(Path::new("/bin/sh"), &["-c", "exec cat /dev/zero"]).expect_err("capped");
    assert!(error.contains("more than"), "{error}");
}

#[cfg(unix)]
#[test]
fn a_daemon_holding_the_pipes_doesnt_hang_the_call() {
    let started = Instant::now();
    let out = run(Path::new("/bin/sh"), &["-c", "sleep 30 & exit 0"]).expect("finishes");
    assert!(out.is_empty());
    assert!(started.elapsed() < Duration::from_secs(10));
}
