//! The log of a server: what `PHUX_LOG`, `PHUX_LOG_FORMAT`, `RUST_LOG` and
//! `--log-level` say of it.

use std::os::unix::fs::PermissionsExt as _;

use serde_json::Value;

use super::*;

impl Fixture {
    /// `phux server --ensure`, with a log as full as `level`.
    pub(super) fn ensure_told(&mut self, level: &str) -> Output {
        let mut ensure = self.command();
        ensure.env("RUST_LOG", level).args(["server", "--ensure"]);
        let output = bounded_output(&mut ensure);
        self.server.capture_pid();
        output
    }
}

/// Runs a server with these options until it is asked to stop, and gives its
/// log. Something is typed into it meanwhile, and shown.
fn log_of(options: &[&str], env: &[(&str, &str)]) -> String {
    let mut fixture = Fixture::new();
    let log = fixture.dir.path().join("logs/own.log");
    let mut command = fixture.command();
    command
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .env("PHUX_LOG", &log)
        .envs(env.iter().copied())
        .args(["server", "--session", "typing", "--seed-command", "cat"])
        .args(options);
    let server = command.spawn().expect("a server");
    let mut server = common::ServerProcess::from_child(server, fixture.socket.clone());
    fixture.server.capture_pid();
    let typed = ["send-keys", "typing", "typed-secret", "Enter"];
    assert_success(&bounded_output(fixture.command().args(typed)));
    let shown = || {
        let shown = bounded_output(fixture.command().args(["snapshot", "typing"]));
        String::from_utf8_lossy(&shown.stdout).contains("typed-secret")
    };
    assert!(common::eventually(Duration::from_secs(5), shown));
    assert_success(&bounded_output(
        fixture.command().args(["server", "stop", "--yes"]),
    ));
    assert!(server.wait_for_exit(Duration::from_secs(15)).is_some());
    let said = std::fs::read_to_string(&log).expect("its log");
    let mode = std::fs::metadata(&log).expect("its log").permissions();
    assert_eq!(mode.mode() & 0o777, 0o600);
    assert!(!said.contains("typed-secret"), "{said}");
    said
}

/// `2027-01-01T17:07:54.324946Z`
fn is_a_time(text: &str) -> bool {
    let digits = text.replace(|c: char| c.is_ascii_digit(), "0");
    digits == "0000-00-00T00:00:00.000000Z"
}

#[test]
fn each_line_has_its_time_and_level() {
    let said = log_of(&[], &[("RUST_LOG", "info")]);
    for line in said.lines() {
        let (time, rest) = line.split_once(' ').unwrap_or_default();
        assert!(is_a_time(time), "{line}");
        let level = rest.split_whitespace().next();
        assert!(matches!(level, Some("INFO" | "WARN" | "ERROR")), "{line}");
    }
    let started = " INFO phux::commands::server::run: phux server started pid=";
    assert_eq!(said.matches(started).count(), 1, "{said}");
}

#[test]
fn each_line_is_json_for_who_wants_it() {
    let json = [("RUST_LOG", "info"), ("PHUX_LOG_FORMAT", "json")];
    let said = log_of(&[], &json);
    let lines: Vec<Value> = said
        .lines()
        .map(|line| serde_json::from_str(line).unwrap_or_else(|why| panic!("{why}: {line}")))
        .collect();
    for line in &lines {
        assert!(line["timestamp"].as_str().is_some_and(is_a_time), "{line}");
        assert!(line["level"].is_string() && line["target"].is_string());
        assert!(line["fields"]["message"].is_string(), "{line}");
    }
    let started = lines
        .iter()
        .find(|line| line["fields"]["message"] == "phux server started")
        .expect("its start");
    assert!(started["fields"]["pid"].is_u64(), "{started}");
}

#[test]
fn the_option_counts_before_the_environment() {
    let said = log_of(&["--log-level", "error"], &[("RUST_LOG", "debug")]);
    assert!(
        !said.contains(" INFO ") && !said.contains(" DEBUG "),
        "{said}"
    );
    let said = log_of(&["--log-level", "trace"], &[("RUST_LOG", "off")]);
    assert!(said.contains("phux server started"), "{said}");
    assert!(said.contains(" DEBUG "), "{said}");
}

#[test]
fn off_is_off_but_for_why_it_does_not_start() {
    assert_eq!(log_of(&[], &[("RUST_LOG", "off")]), "");
    assert_eq!(log_of(&["--log-level", "off"], &[("RUST_LOG", "info")]), "");
    let fixture = Fixture::new();
    std::fs::create_dir_all(fixture.dir.path().join("phux")).expect("folder");
    fixture.config("[defaults\n");
    let refused = bounded_output(fixture.command().arg("server"));
    assert!(!refused.status.success());
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(said.contains("phux: error: server"), "{said}");
}

/// Why a config can't be read says where, and doesn't repeat what is there.
#[test]
fn a_broken_config_is_named_without_what_it_holds() {
    let broken = [
        "[defaults]\nshell = \"the-secret\n",
        "[defaults]\nhistory-limit = \"the-secret\"\n",
    ];
    for config in broken {
        let fixture = Fixture::new();
        std::fs::create_dir_all(fixture.dir.path().join("phux")).expect("folder");
        fixture.config(config);
        let log = fixture.dir.path().join("logs/own.log");
        let mut command = fixture.command();
        command.env("PHUX_LOG", &log).arg("server");
        let refused = bounded_output(&mut command);
        assert!(!refused.status.success(), "{config}");
        let kept = std::fs::read_to_string(&log).unwrap_or_default();
        assert!(!kept.contains("the-secret"), "{kept}");
    }
}

/// However short a server lives, and whatever it logs itself.
#[test]
fn a_log_that_grew_too_long_is_put_away() {
    let mut fixture = Fixture::new();
    let state = fixture.dir.path().join("phux-ensure");
    std::fs::create_dir_all(&state).expect("its folder");
    let log = state.join("server.log");
    std::fs::File::create(&log)
        .and_then(|file| file.set_len(8 * 1024 * 1024 + 1))
        .expect("a long log");
    let mut command = fixture.command();
    command
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .arg("server");
    let server = command.spawn().expect("a server");
    let _server = common::ServerProcess::from_child(server, fixture.socket.clone());
    fixture.server.capture_pid();
    let old = state.join("server.log.1");
    let is_short = || {
        let len = |path| std::fs::metadata(path).map_or(0, |is| is.len());
        len(&old) > 8 * 1024 * 1024 && len(&log) == 0
    };
    assert!(common::eventually(Duration::from_secs(15), is_short));
}
