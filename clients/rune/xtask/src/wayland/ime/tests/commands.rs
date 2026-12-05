//! Single observations of `sh -c` scripts, and the reply parsers.

use super::*;

const NAME: &str = "seats-before.json";
const ARTIFACT: &str = "wayland-ime-seats-before.json";
const PREVIOUS: (&str, &str) = ("[{\"name\":\"seat0\",\"capabilities\":0}]\n", "previous\n");
const NEXT: (&str, &str) = (
    "[{\"name\":\"seat0\",\"capabilities\":2}]\n",
    "new stderr\n",
);

/// `sh -c` printing `NEXT`, then `rest`.
fn script(rest: &str) -> Vec<String> {
    let print = format!(
        "printf '%s' '{}'; printf '%s' '{}' >&2; {rest}",
        NEXT.0, NEXT.1
    );
    vec!["sh".into(), "-c".into(), print]
}

/// A diagnostic started at virtual time 100 (deadline 109), then moved to `now`.
fn unit(now: f64) -> (tempfile::TempDir, Rc<Fake>, Diagnostic) {
    let directory = tempfile::tempdir().unwrap();
    let host = Rc::new(Fake {
        now: Cell::new(100.0),
        ..Fake::default()
    });
    let root = directory.path().display().to_string();
    let args = [
        root,
        "app".into(),
        "phux".into(),
        "socket".into(),
        "session".into(),
    ];
    let diagnostic = Diagnostic::new(args, Box::new(Rc::clone(&host))).unwrap();
    host.now.set(now);
    (directory, host, diagnostic)
}

fn seed_previous(root: &Path) {
    fs::write(root.join(ARTIFACT), PREVIOUS.0).unwrap();
    fs::write(root.join(format!("{ARTIFACT}.stderr.log")), PREVIOUS.1).unwrap();
}

fn assert_pair(root: &Path, (out, err): (&str, &str)) {
    assert_eq!(fs::read_to_string(root.join(ARTIFACT)).unwrap(), out);
    assert_eq!(
        fs::read_to_string(root.join(format!("{ARTIFACT}.stderr.log"))).unwrap(),
        err
    );
}

/// The failed attempt's output kept as `.log` evidence, and recorded.
fn assert_failed_attempt(root: &Path, (out, err): (&str, &str), error: &str) {
    let [stdout, stderr] = ["stdout", "stderr"].map(|s| format!("{ARTIFACT}.failed.{s}.log"));
    assert_eq!(fs::read_to_string(root.join(&stdout)).unwrap(), out);
    assert_eq!(fs::read_to_string(root.join(&stderr)).unwrap(), err);
    let stages = json_lines(&root.join(STAGES));
    let failed = stages
        .iter()
        .rfind(|s| s["stage"] == "command-observation-failed")
        .unwrap();
    assert!(
        failed["error"].as_str().unwrap().contains(error),
        "{failed}"
    );
    assert_eq!(
        [&failed["stdout"], &failed["stderr"]],
        [&json!(stdout), &json!(stderr)]
    );
}

#[test]
fn the_startup_deadline_is_shared_and_exactly_nine_seconds() {
    let (_directory, host, mut driver) = unit(108.0);
    assert!(close(driver.deadline, 109.0));
    driver.wait_for("first", |_| Ok(true)).unwrap();
    host.now.set(109.0);
    let error = driver.wait_for("second", |_| Ok(true)).unwrap_err();
    assert_eq!(error.to_string(), "timed out waiting for second");
    let error = driver.compose().unwrap_err().to_string();
    assert!(error.contains("before injection"), "{error}");
    assert!(close(driver.deadline, 109.0));
}

#[test]
fn commands_are_clipped_to_the_remaining_deadline() {
    let (_directory, host, driver) = unit(108.75);
    driver.command(&script(""), "bounded.log", 20.0).unwrap();
    assert!(close(host.calls.borrow()[0].1, 0.25));
}

#[test]
fn an_expired_deadline_runs_nothing_and_keeps_the_previous_observation() {
    let (directory, host, driver) = unit(109.0);
    let root = directory.path();
    let error = driver
        .command(&script(""), "never-ran.log", 1.0)
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "deadline expired before wayland-ime-never-ran.log"
    );
    let names: Vec<_> = fs::read_dir(root)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, [STAGES]);
    seed_previous(root);
    driver.command(&script(""), NAME, 1.0).unwrap_err();
    assert!(host.calls.borrow().is_empty());
    assert_pair(root, PREVIOUS);
    let stages = json_lines(&root.join(STAGES));
    let skipped = &stages[stages.len() - 1];
    assert_eq!(skipped["stage"], "command-not-executed");
    assert_eq!(
        [&skipped["artifact"], &skipped["status"]],
        [ARTIFACT, "deadline-expired"]
    );
}

#[test]
fn a_timeout_keeps_the_previous_observation_and_the_partial_output() {
    let (directory, host, driver) = unit(108.999);
    seed_previous(directory.path());
    let error = driver.command(&script(""), NAME, 1.0).unwrap_err();
    assert!(error.to_string().contains("timed out"), "{error}");
    assert!(close(host.calls.borrow()[0].1, 0.001));
    assert_pair(directory.path(), PREVIOUS);
    assert_failed_attempt(directory.path(), NEXT, "timed out");
}

#[test]
fn a_failed_exit_publishes_nothing_and_records_the_attempt() {
    let (directory, _host, driver) = unit(108.0);
    let root = directory.path();
    let error = driver.command(&script("exit 6"), NAME, 1.0).unwrap_err();
    assert!(
        error.to_string().starts_with("command failed (6): sh -c"),
        "{error}"
    );
    assert!(!root.join(ARTIFACT).exists());
    assert!(!root.join(format!("{ARTIFACT}.stderr.log")).exists());
    assert_failed_attempt(root, NEXT, "command failed (6)");
    seed_previous(root);
    driver.command(&script("exit 7"), NAME, 1.0).unwrap_err();
    assert_pair(root, PREVIOUS);
    assert_failed_attempt(root, NEXT, "command failed (7)");
}

#[test]
fn a_spawn_error_keeps_the_previous_observation() {
    let (directory, _host, driver) = unit(108.0);
    seed_previous(directory.path());
    let missing = argv("no-such-wayland-fixture-program");
    let error = driver.command(&missing, NAME, 1.0).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("no-such-wayland-fixture-program"),
        "{error}"
    );
    assert_pair(directory.path(), PREVIOUS);
    assert_failed_attempt(
        directory.path(),
        ("", ""),
        "no-such-wayland-fixture-program",
    );
}

#[test]
fn a_completed_command_replaces_both_files_only_after_it_exits() {
    let (directory, host, driver) = unit(108.0);
    let root = directory.path().to_path_buf();
    seed_previous(&root);
    *host.during.borrow_mut() = Some(Box::new(move || assert_pair(&root, PREVIOUS)));
    let reply = driver.command(&script(""), NAME, 1.0).unwrap();
    assert_eq!(reply, NEXT.0);
    let root = directory.path();
    assert_pair(root, NEXT);
    // Only the observation and the stage log remain, all exported as evidence.
    let names = fs::read_dir(root).unwrap().map(|e| e.unwrap().file_name());
    let mut names: Vec<String> = names.map(|n| n.to_string_lossy().into_owned()).collect();
    names.sort();
    assert_eq!(names, [ARTIFACT, &format!("{ARTIFACT}.stderr.log"), STAGES]);
    for name in names {
        let extension = name.rsplit('.').next().unwrap();
        assert!(
            crate::qualify::EVIDENCE_EXTENSIONS.contains(&extension),
            "{name}"
        );
    }
}

#[test]
fn a_malformed_reply_is_published_before_the_parser_rejects_it() {
    let (directory, _host, driver) = unit(108.0);
    let malformed = argv("echo not seat JSON");
    let reply = driver.command(&malformed, NAME, 1.0).unwrap();
    let published = fs::read_to_string(directory.path().join(ARTIFACT)).unwrap();
    assert_eq!(published, "not seat JSON\n");
    assert!(seat_keyboard_ready(&reply).is_err());
}

#[test]
fn work_that_ends_past_the_deadline_never_counts_as_ready() {
    let (directory, host, mut driver) = unit(108.75);
    let ready = |d: &Diagnostic| Ok(!d.command(&script(""), NAME, 1.0)?.is_empty());
    let error = driver.wait_for("ready", ready).unwrap_err();
    assert_eq!(error.to_string(), "timed out waiting for ready");
    assert!(close(host.now.get(), 109.0));
    assert_eq!(host.calls.borrow().len(), 1);
    assert_pair(directory.path(), NEXT);
    let stages = json_lines(&directory.path().join(STAGES));
    assert!(!stages.iter().any(|s| s["stage"] == "predicate-ready"));
}

#[test]
fn context_tokens_cannot_be_joined_across_input_contexts() {
    let split = "program:sh.phux.rune frontend:wayland_v2 focus:0\n\
                 program:other frontend:wayland_v2 focus:1";
    assert!(!focused_context(split));
    assert!(!focused_context(
        "program:sh.phux.rune frontend:wayland_v2 focus:10"
    ));
    let dbus = r#"string "IC program:sh.phux.rune frontend:wayland_v2 cap:52 focus:1""#;
    assert!(focused_context(dbus));
    assert!(focused_context(&format!(r"other\n{dbus}")));
}

#[test]
fn only_seat0_with_the_keyboard_bit_is_ready() {
    for capabilities in [2, 3, 6, 7] {
        let reply = json!([{"name": "seat0", "capabilities": capabilities}]).to_string();
        assert!(seat_keyboard_ready(&reply).unwrap(), "{reply}");
    }
    let mut cases = vec![json!([]), json!([{"name": "seat1", "capabilities": 2}])];
    for capabilities in [0, 1, 4] {
        let seat0 = json!({"name": "seat0", "capabilities": capabilities});
        cases.push(json!([{"name": "seat1", "capabilities": 2}, seat0]));
    }
    for seats in cases {
        assert!(!seat_keyboard_ready(&seats.to_string()).unwrap(), "{seats}");
    }
}

#[test]
fn malformed_seat_replies_fail_closed() {
    let mut replies = ["not JSON", "", "{}", "null", "2", "[null]", "[2]"]
        .map(String::from)
        .to_vec();
    for capabilities in [json!(null), json!(true), json!("2"), json!(2.0), json!(-1)] {
        replies.push(json!([{"name": "seat0", "capabilities": capabilities}]).to_string());
    }
    replies.push(r#"[{"name": "seat0"}]"#.into());
    replies.push(r#"[{"name": "seat0", "capabilities": 2}, null]"#.into());
    for reply in replies {
        assert!(seat_keyboard_ready(&reply).is_err(), "{reply}");
    }
}
