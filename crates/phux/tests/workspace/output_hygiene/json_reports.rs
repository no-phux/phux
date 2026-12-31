// `--json` on the verbs that used to answer only in prose.

/// Run `args` in a fresh isolated environment; `(status, stdout document)`.
fn json_report(env: &SweepEnv, args: &[&str]) -> (i32, serde_json::Value) {
    let out = env.command(args).output().expect("run phux");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let doc = serde_json::from_str(stdout.trim()).unwrap_or_else(|err| {
        panic!(
            "{args:?}: stdout is not one JSON document ({err}): {stdout:?}; stderr={}",
            String::from_utf8_lossy(&out.stderr)
        )
    });
    (out.status.code().expect("exit status"), doc)
}

#[test]
fn config_path_json_names_the_file_and_whether_it_exists() {
    let env = SweepEnv::new();
    let (status, doc) = json_report(&env, &["config", "path", "--json"]);
    assert_eq!(status, 0, "{doc}");
    assert_eq!(doc["schema_version"], 1);
    assert_eq!(doc["exists"], false, "{doc}");
    let path = doc["path"].as_str().expect("path");
    assert!(path.ends_with("phux/config.toml"), "{doc}");
}

#[test]
fn service_status_json_is_a_document_even_with_no_unit() {
    let env = SweepEnv::new();
    let (status, doc) = json_report(&env, &["service", "status", "--json"]);
    assert_eq!(status, 0, "an absent unit is an answer, not a failure: {doc}");
    assert_eq!(doc["schema_version"], 1);
    assert_eq!(doc["installed"], false, "{doc}");
    assert_eq!(doc["state"], "not_installed", "{doc}");
    assert_eq!(doc["running"], false, "{doc}");
}

#[test]
fn prose_verbs_report_their_lines_as_one_document() {
    let env = SweepEnv::new();
    let (status, doc) = json_report(&env, &["service", "prune-logs", "--dry-run", "--json"]);
    assert_eq!(status, 0, "{doc}");
    assert_eq!(doc["command"], "service prune-logs");
    assert_eq!(doc["ok"], true);
    let lines = doc["lines"].as_array().expect("lines");
    assert!(
        lines.iter().any(|line| line.as_str().is_some_and(|l| l.contains("client logs"))),
        "{doc}"
    );

    let (status, doc) = json_report(&env, &["config", "init", "--json"]);
    assert_eq!(status, 0, "{doc}");
    assert_eq!(doc["command"], "config init");
    let (_, path) = json_report(&env, &["config", "path", "--json"]);
    assert_eq!(path["exists"], true, "config init wrote the file: {path}");
}

#[test]
fn a_failed_prose_verb_under_json_is_one_error_line() {
    let env = SweepEnv::new();
    let out = env
        .command(&["theme", "remove", "no-such-theme", "--json"])
        .output()
        .expect("run phux");
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty(), "{:?}", String::from_utf8_lossy(&out.stdout));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(stderr.lines().count(), 1, "{stderr}");
    let doc: serde_json::Value = serde_json::from_str(stderr.trim()).expect("error JSON");
    assert_eq!(doc["exit_code"], 1, "{doc}");
    assert!(doc["error"]["message"].as_str().is_some_and(|m| m.contains("no-such-theme")), "{doc}");
}

/// Issue #2796: what the desktop app has, the CLI knows too.
#[test]
fn a_theme_of_the_desktop_app_can_be_listed_shown_and_set() {
    let env = SweepEnv::new();
    let (status, doc) = json_report(&env, &["theme", "set", "nord", "--json"]);
    assert_eq!(status, 0, "{doc}");
    let (_, list) = json_report(&env, &["theme", "list", "--json"]);
    assert_eq!(list["active"], "nord", "{list}");
    let nord = serde_json::json!({"name": "nord", "dir": null, "source": {"source": "built_in"}});
    assert!(list["themes"].as_array().is_some_and(|all| all.contains(&nord)), "{list}");
    let (_, shown) = json_report(&env, &["theme", "show", "--json"]);
    assert_eq!(shown["theme"]["colors"]["accent"], "#88c0d0", "{shown}");
    let out = env.command(&["theme", "remove", "nord"]).output().expect("run phux");
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("nord is built in"), "{out:?}");
}

#[test]
fn terminfo_status_follows_setup() {
    let env = SweepEnv::new();
    let status = |env: &SweepEnv| {
        let mut cmd = env.command(&["terminfo", "status", "--json"]);
        cmd.env_remove("TERMINFO").env_remove("TERMINFO_DIRS");
        let out = cmd.output().expect("run phux");
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        serde_json::from_slice::<serde_json::Value>(&out.stdout).expect("status JSON")
    };
    let before = status(&env);
    assert_eq!(before["configured"], "auto", "{before}");
    assert_eq!(before["term"], "xterm-256color", "{before}");
    assert_eq!(before["reason"], "not-installed", "{before}");

    // `setup` needs ncurses' `tic`; a machine without it keeps the fallback.
    if Command::new("tic").arg("-V").output().is_err() {
        return;
    }
    let (code, doc) = json_report(&env, &["terminfo", "setup", "--json"]);
    assert_eq!(code, 0, "{doc}");
    assert!(std::path::Path::new(doc["ssh_guard"].as_str().expect("guard")).is_file(), "{doc}");
    let after = status(&env);
    assert_eq!(after["term"], "xterm-phux", "{after}");
    assert_eq!(after["reason"], "installed", "{after}");
    let entry = after["entry"].as_str().expect("entry path");
    assert!(entry.starts_with(env.dir.path().join("home").to_str().expect("utf-8")), "{after}");
}

/// A fake `ssh` that records its argv and stdin under `dir`, then runs `tail`.
fn fake_ssh(dir: &std::path::Path, tail: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt as _;
    let script = dir.join("fake-ssh");
    let body = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{args}'\ncat > '{stdin}'\n{tail}\n",
        args = dir.join("ssh-args").display(),
        stdin = dir.join("ssh-stdin").display(),
    );
    std::fs::write(&script, body).expect("write fake ssh");
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    script
}

#[test]
fn terminfo_host_rides_the_batch_ssh_path_with_the_source_on_stdin() {
    let env = SweepEnv::new();
    let ssh = fake_ssh(env.dir.path(), "exit 0");
    let out = env
        .command(&["terminfo", "host", "me@box", "--json"])
        .env("PHUX_SSH", &ssh)
        .output()
        .expect("run phux");
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).expect("host JSON");
    assert_eq!(doc["host"], "me@box", "{doc}");
    assert_eq!(doc["installed"], "xterm-phux", "{doc}");

    // The shared batch path: it also carries the ControlPath of the master
    // `login` opened, and a dead host fails in seconds instead of hanging.
    let args = std::fs::read_to_string(env.dir.path().join("ssh-args")).expect("ssh args");
    for option in ["BatchMode=yes", "ConnectTimeout=10"] {
        assert!(args.lines().any(|arg| arg == option), "{option} missing: {args}");
    }
    assert!(args.lines().any(|arg| arg == "me@box"), "{args}");
    assert!(args.trim_end().ends_with("tic -x -o \"$HOME/.terminfo\" -"), "{args}");
    let stdin = std::fs::read_to_string(env.dir.path().join("ssh-stdin")).expect("ssh stdin");
    assert!(stdin.contains("xterm-phux|"), "the terminfo source rides stdin: {stdin:?}");
}

#[test]
fn terminfo_host_reports_an_unreachable_host_as_a_transport_refusal() {
    let env = SweepEnv::new();
    let tail = "echo 'ssh: connect to host box port 22: Operation timed out' >&2\nexit 255";
    let ssh = fake_ssh(env.dir.path(), tail);
    let out = env
        .command(&["terminfo", "host", "box", "--json"])
        .env("PHUX_SSH", &ssh)
        .output()
        .expect("run phux");
    assert_eq!(out.status.code(), Some(4), "unreachable is exit 4: {out:?}");
    assert!(out.stdout.is_empty(), "{:?}", String::from_utf8_lossy(&out.stdout));
    let doc: serde_json::Value = serde_json::from_slice(&out.stderr).expect("error JSON");
    assert_eq!(doc["error"]["code"], "transport", "{doc}");
    let message = doc["error"]["message"].as_str().expect("message");
    assert!(message.contains("Operation timed out"), "{doc}");
}
