use super::*;
use std::fs;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn assignment(dir: &std::path::Path, target: &str, session: &str) -> Value {
    let offline = |args: &[&str]| {
        common::Out::of(common::phux_cmd(runner::phux_bin()).arg("fleet").args(args)).json()
    };
    let key = dir.join("issuer.key");
    let key = key.to_str().unwrap();
    let public = offline(&["keygen", "--key", key]);
    fs::DirBuilder::new()
        .mode(0o700)
        .create(dir.join("ledger"))
        .unwrap();
    let policy = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(dir.join("policy.json"))
        .unwrap();
    let probe = concat!(
        "test ! -t 0 && test ! -t 1 && test ! -t 2 && ",
        r#"test -z "${SERVER_SECRET+x}" && test -z "${CLIENT_SECRET+x}""#
    );
    serde_json::to_writer(
        policy,
        &json!({
            "issuer": "dispatcher", "public_key": public["public_key"],
            "target": target, "profile": "worker", "session": session,
            "kind": "process", "cwd": dir, "argv": ["/bin/sh", "-c", probe],
            "max_age_seconds": 600
        }),
    )
    .unwrap();
    let expires = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + 300;
    offline(&[
        "assign",
        "--key",
        key,
        "--issuer",
        "dispatcher",
        "--target",
        target,
        "--profile",
        "worker",
        "--operation",
        "0123456789abcdef0123456789abcdef",
        "--expires-at",
        &expires.to_string(),
    ])
}

fn empty_session(prefix: &str) -> (common::ServerGuard, String) {
    let server = common::ServerGuard::builder(prefix)
        .isolated_home()
        .env("SERVER_SECRET", "server-canary")
        .start_with(|cmd| {
            cmd.arg("--no-seed");
        });
    server.json(&["new", "--empty", "--json", "-s", "jobs"]);
    let before = server.json(&["ls", "--json"]);
    assert_eq!(before["sessions"].as_array().unwrap().len(), 1);
    assert_eq!(before["sessions"][0]["name"], "jobs");
    assert_eq!(before["terminals"], json!([]));
    assert_eq!(before["resources"], json!([]));
    let session = before["sessions"][0]["key"].as_str().unwrap().to_owned();
    (server, session)
}

fn assert_created(receipt: &Value, session: &str, operation: &str) {
    assert_eq!(receipt["session"], session);
    assert_eq!(receipt["replayed"], false);
    assert_eq!(receipt["idempotency_key"], operation);
    assert_eq!(receipt["execution_ref"]["authority"], receipt["authority"]);
    assert_eq!(
        receipt["execution_ref"]["resource"],
        receipt["resource"].as_str().unwrap()
    );
}

#[test]
fn fleet_recovers_one_process_without_a_terminal_or_inherited_secrets() {
    let (server, session) = empty_session("fleet-process");
    let api = server.json(&["api", "list", "--json"]);
    let target = api["authority"].as_str().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let signed = assignment(dir.path(), target, &session);
    let deliver = |verb: &str| {
        let mut child = server
            .cmd(&["fleet", verb, "--policy"])
            .arg(dir.path().join("policy.json"))
            .arg("--ledger")
            .arg(dir.path().join("ledger"))
            .env("CLIENT_SECRET", "client-canary")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        serde_json::to_writer(child.stdin.take().unwrap(), &signed).unwrap();
        common::Out::from(child.wait_with_output().unwrap()).json()
    };
    let applied = deliver("apply");
    assert_eq!(applied["lookup"], false);
    let receipt = &applied["receipt"];
    assert_eq!(receipt["authority"], target);
    assert_created(
        receipt,
        &session,
        applied["idempotency_key"].as_str().unwrap(),
    );

    let recovered = deliver("recover");
    assert_eq!(recovered["lookup"], true);
    assert_eq!(recovered["idempotency_key"], applied["idempotency_key"]);
    let mut expected = receipt.clone();
    expected["replayed"] = json!(true);
    assert_eq!(recovered["receipt"], expected);
    assert_exit(&server, &recovered["receipt"], 0);
    // Redelivery after exit must look up the original activation.
    assert_eq!(deliver("apply"), recovered);
    assert_only_process(&server, receipt);
}

#[test]
fn direct_process_retry_and_conflict_preserve_the_original_execution() {
    let (server, session) = empty_session("direct-process");
    let operation = "1234567890abcdef1234567890abcdef";
    let create = |script: &'static str| {
        [
            "process",
            "create",
            "--session",
            session.as_str(),
            "--operation",
            operation,
            "--cwd",
            "/",
            "--",
            "/bin/sh",
            "-c",
            script,
        ]
    };
    let lookup = [
        "process",
        "operation",
        "--session",
        &session,
        "--operation",
        operation,
    ];
    let mut expected = server.json(&create("exit 17"));
    assert_created(&expected, &session, operation);
    expected["replayed"] = json!(true);
    let recovered = server.json(&lookup);
    assert_eq!(recovered, expected);
    assert_exit(&server, &recovered, 17);
    assert_eq!(server.json(&create("exit 17")), expected);

    let (code, stdout, stderr) = server.run(&create("exit 18"));
    assert_eq!(code, 1, "{stdout}\n{stderr}");
    assert!(stdout.is_empty(), "{stdout}");
    let error: Value = serde_json::from_str(&stderr).unwrap();
    assert_eq!(
        error["error"]["message"],
        "the operation id was already used for a different request"
    );
    assert_eq!(server.json(&lookup), expected);
    assert_only_process(&server, &expected);
}

#[test]
fn killing_a_session_reaps_its_running_process() {
    use nix::{errno::Errno, sys::signal::kill, unistd::Pid};

    let (server, session) = empty_session("process-kill");
    // Keep the server alive so shutdown cannot mask a missed session cancellation.
    server.json(&["new", "--empty", "--json", "-s", "survivor"]);
    let dir = tempfile::tempdir().unwrap();
    let operation = "1234567890abcdef1234567890abcdef";
    let receipt = server.json(&[
        "process",
        "create",
        "--session",
        &session,
        "--operation",
        operation,
        "--cwd",
        dir.path().to_str().unwrap(),
        "--",
        "/bin/sh",
        "-c",
        "echo $$ > child.pid && exec /bin/sleep 60",
    ]);
    assert_created(&receipt, &session, operation);
    let pid = common::until(Duration::from_secs(8), || {
        fs::read_to_string(dir.path().join("child.pid"))
            .ok()?
            .trim()
            .parse::<i32>()
            .ok()
    })
    .expect("child did not publish its PID");
    assert!(pid > 1);
    let pid = Pid::from_raw(pid);
    // Signal zero probes existence without sending a signal, even on PID reuse.
    assert_eq!(kill(pid, None), Ok(()));
    server.success(&["kill", "--yes", "jobs"]);
    let reaped = || kill(pid, None) == Err(Errno::ESRCH);
    assert!(
        common::eventually(Duration::from_secs(8), reaped),
        "session kill did not reap child {pid}"
    );
    let remaining = server.json(&["ls", "--json"]);
    assert_eq!(remaining["sessions"].as_array().unwrap().len(), 1);
    assert_eq!(remaining["sessions"][0]["name"], "survivor");
}

#[test]
fn process_stop_is_pinned_and_replayable() {
    let (server, session) = empty_session("process-stop");
    let receipt = server.json(&[
        "process",
        "create",
        "--session",
        &session,
        "--operation",
        "1234567890abcdef1234567890abcdef",
        "--cwd",
        "/",
        "--",
        "/bin/sleep",
        "60",
    ]);
    let execution = &receipt["execution_ref"];
    let stop = |pin: &Value, confirm: &[&str]| {
        let pin = pin.to_string();
        let mut args = vec![
            "process",
            "stop",
            "--operation",
            "2234567890abcdef1234567890abcdef",
            "--execution-json",
            &pin,
        ];
        args.extend_from_slice(confirm);
        server.run(&args)
    };
    let (code, stdout, stderr) = stop(execution, &[]);
    assert_eq!(code, 2, "{stdout} {stderr}");
    assert!(stdout.is_empty());
    let error: Value = serde_json::from_str(&stderr).unwrap();
    assert_eq!(error["error"]["code"], "confirmation_required");
    let stop = |pin: &Value| stop(pin, &["--yes"]);
    for (field, wrong) in [
        ("authority", json!(SESSION)),
        ("activation", json!(2)),
        ("instance", json!("abababababababababababababababab")),
    ] {
        let mut stale = execution.clone();
        stale[field] = wrong;
        assert_ne!(stop(&stale).0, 0, "{field}");
    }
    let (code, stdout, stderr) = stop(execution);
    assert_eq!(code, 0, "{stdout} {stderr}");
    assert_eq!(
        observation(&server, &receipt)["outcome"],
        json!({"type":"signaled","signal":9})
    );
    assert_eq!(stop(execution).0, 0);
}

#[test]
fn failed_process_launch_replays_the_original_failure() {
    let (server, session) = empty_session("process-failed");
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("missing");
    let operation = "1234567890abcdef1234567890abcdef";
    let create = [
        "process",
        "create",
        "--session",
        &session,
        "--operation",
        operation,
        "--cwd",
        "/",
        "--",
        program.to_str().unwrap(),
        "-c",
        "exit 0",
    ];
    let mut receipt = server.json(&create);
    assert_created(&receipt, &session, operation);
    assert_launch_failed(&server, &receipt);

    // The same argv would now succeed if replay started a fresh execution.
    std::os::unix::fs::symlink("/bin/sh", &program).unwrap();
    receipt["replayed"] = json!(true);
    let lookup = server.json(&[
        "process",
        "operation",
        "--session",
        &session,
        "--operation",
        operation,
    ]);
    assert_eq!(lookup, receipt);
    let replay = server.json(&create);
    assert_eq!(replay, receipt);
    assert_launch_failed(&server, &replay);
    assert_only_process(&server, &receipt);
}

fn assert_launch_failed(server: &common::ServerGuard, receipt: &Value) {
    let failed = observation(server, receipt);
    assert_eq!(failed["state"], "failed");
    assert_eq!(failed["outcome"], json!({"type": "unobserved"}));
}

fn observation(server: &common::ServerGuard, receipt: &Value) -> Value {
    let execution = &receipt["execution_ref"];
    let result = server.json(&[
        "api",
        "call",
        "execution.result",
        "--request-json",
        &json!({"execution": execution, "timeout_secs": 8}).to_string(),
    ]);
    assert_eq!(result["execution"], *execution);
    assert_eq!(result["status"], "observed");
    result["observation"].clone()
}

fn assert_exit(server: &common::ServerGuard, receipt: &Value, code: i32) {
    assert_eq!(
        observation(server, receipt)["outcome"],
        json!({"type": "exited", "code": code})
    );
}

fn assert_only_process(server: &common::ServerGuard, receipt: &Value) {
    let after = server.json(&["ls", "--json"]);
    assert_eq!(after["terminals"], json!([]));
    assert_eq!(after["resources"], json!([]));
    assert_eq!(after["sessions"][0]["members"], 1);
    let rows = server.json(&[
        "resource",
        "list",
        "--session",
        receipt["session"].as_str().unwrap(),
    ]);
    assert_eq!(rows.as_array().unwrap().len(), 1);
    assert_eq!(rows[0]["kind"], "process");
    assert_eq!(rows[0]["resource"], receipt["resource"]);
    assert!(rows[0]["terminal_id"].is_null());
}
