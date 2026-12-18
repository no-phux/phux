use super::*;
use std::fs;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::time::{SystemTime, UNIX_EPOCH};

const OPERATION: &str = "0123456789abcdef0123456789abcdef";

fn offline(args: &[&str]) -> Value {
    common::Out::of(common::phux_cmd(runner::phux_bin()).arg("fleet").args(args)).json()
}

fn prepare(dir: &tempfile::TempDir, target: &str, session: &str) -> Value {
    sign_assignment(
        dir,
        target,
        session,
        json!({"argv": ["/bin/sleep", "60"]}),
        600,
    )
}

pub(super) fn sign_assignment(
    dir: &tempfile::TempDir,
    target: &str,
    session: &str,
    mut policy: Value,
    lifetime_secs: u64,
) -> Value {
    let key = dir.path().join("issuer.key");
    let key = key.to_str().unwrap();
    let public = offline(&["keygen", "--key", key]);
    let ledger = dir.path().join("ledger");
    fs::DirBuilder::new().mode(0o700).create(&ledger).unwrap();
    let file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(dir.path().join("policy.json"))
        .unwrap();
    policy["issuer"] = json!("dispatcher");
    policy["public_key"] = public["public_key"].clone();
    policy["target"] = json!(target);
    policy["profile"] = json!("worker");
    policy["session"] = json!(session);
    policy["cwd"] = json!(dir.path());
    policy["max_age_seconds"] = json!(600);
    serde_json::to_writer(file, &policy).unwrap();
    let expires = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + lifetime_secs;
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
        OPERATION,
        "--expires-at",
        &expires.to_string(),
    ])
}

fn deliver(
    server: &common::ServerGuard,
    dir: &tempfile::TempDir,
    verb: &str,
    envelope: &Value,
) -> common::Out {
    let mut child = server
        .cmd(&["fleet", verb, "--policy"])
        .arg(dir.path().join("policy.json"))
        .arg("--ledger")
        .arg(dir.path().join("ledger"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    serde_json::to_writer(child.stdin.take().unwrap(), envelope).unwrap();
    child.wait_with_output().unwrap().into()
}

#[test]
fn wrong_server_consumes_attempt_without_launch_or_automatic_retry() {
    let origin = common::ServerGuard::start("fleet-origin");
    let other = common::ServerGuard::start("fleet-other");
    let api = origin.json(&["api", "list", "--json"]);
    let inventory = origin.json(&["ls", "--json"]);
    let session = inventory["sessions"][0]["key"].as_str().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let signed = prepare(&dir, api["authority"].as_str().unwrap(), session);
    let before = other.json(&["ls", "--json"]);
    let rejected = deliver(&other, &dir, "apply", &signed);
    assert!(!rejected.success());
    assert!(
        rejected.stderr.contains("authority mismatch"),
        "{rejected:?}"
    );
    for verb in ["apply", "recover"] {
        assert!(!deliver(&origin, &dir, verb, &signed).success());
    }
    for (server, initial) in [(&origin, inventory), (&other, before)] {
        let after = server.json(&["ls", "--json"]);
        assert_eq!(
            after["resources"].as_array().unwrap().len(),
            initial["resources"].as_array().unwrap().len()
        );
    }
}

#[test]
fn fleet_assign_apply_recover() {
    let server = common::ServerGuard::start("fleet-assign");
    let api = server.json(&["api", "list", "--json"]);
    let target = api["authority"].as_str().unwrap();
    let inventory = server.json(&["ls", "--json"]);
    let session = inventory["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "work")
        .unwrap()["key"]
        .as_str()
        .unwrap();
    let initial = inventory["resources"].as_array().unwrap().len();
    let count = || {
        server.json(&["ls", "--json"])["resources"]
            .as_array()
            .unwrap()
            .len()
    };
    let dir = tempfile::tempdir().unwrap();
    let signed = prepare(&dir, target, session);
    let receive = |verb: &str, envelope: &Value| deliver(&server, &dir, verb, envelope);

    assert_rejections_leave_ledger_empty(&server, &dir, &signed);
    assert_eq!(count(), initial);

    let applied = receive("apply", &signed).json();
    assert_eq!(applied["schema"], "phux.assignment.receipt/v1");
    assert_eq!(applied["operation"], OPERATION);
    assert_eq!(applied["target"], target);
    assert_eq!(applied["session"], session);
    assert_eq!(applied["lookup"], false);
    let key = applied["idempotency_key"].as_str().unwrap();
    let created = &applied["receipt"];
    assert_eq!(created["authority"], target);
    assert_eq!(created["session"], session);
    assert_eq!(created["idempotency_key"], key);
    assert_eq!(created["replayed"], false);
    assert_eq!(created["execution"]["state"], "running");
    let actual = recover(&server, session, key);
    assert_eq!(actual["replayed"], true);
    for field in ["resource", "placement", "execution_ref"] {
        assert!(!created[field].is_null());
        assert_eq!(created[field], actual[field]);
    }
    for verb in ["apply", "recover"] {
        let lookup = receive(verb, &signed).json();
        assert_eq!(lookup["lookup"], true);
        assert_eq!(lookup["idempotency_key"], key);
        assert_eq!(lookup["receipt"], actual);
    }
    assert_eq!(count(), initial + 1);
}

fn assert_rejections_leave_ledger_empty(
    server: &common::ServerGuard,
    dir: &tempfile::TempDir,
    signed: &Value,
) {
    let missing = deliver(server, dir, "recover", signed);
    assert!(!missing.success(), "{missing:?}");
    assert!(
        missing.stderr.contains("could not open fleet reservation"),
        "{missing:?}"
    );
    let mut tampered = signed.clone();
    tampered["assignment"]["expires"] =
        json!(signed["assignment"]["expires"].as_u64().unwrap() + 1);
    for verb in ["apply", "recover"] {
        let rejected = deliver(server, dir, verb, &tampered);
        assert!(!rejected.success(), "{rejected:?}");
        assert!(
            rejected.stderr.contains("invalid assignment signature"),
            "{rejected:?}"
        );
    }
    assert_eq!(fs::read_dir(dir.path().join("ledger")).unwrap().count(), 0);
}
