//! The lane's owned resources and bounded commands: entry refusals, server,
//! simulator creation, settling, launch and cleanup.

use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::process::Command;

use clap::Parser as _;
use serde_json::json;

use super::super::lane::*;
use super::super::server::server_environment;
use super::super::{Cli, qualify, simulator_bundle_id};
use super::{Fixture, Reply, UDID, error, ok, read};

pub(super) fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

fn write_app(app: &Path, id: &str, platforms: &[&str]) {
    fs::create_dir_all(app).unwrap();
    let platforms = platforms
        .iter()
        .map(|p| plist::Value::String((*p).to_owned()))
        .collect();
    let mut info = plist::Dictionary::new();
    info.insert(
        "CFBundleIdentifier".into(),
        plist::Value::String(id.to_owned()),
    );
    info.insert(
        "CFBundleSupportedPlatforms".into(),
        plist::Value::Array(platforms),
    );
    plist::Value::Dictionary(info)
        .to_file_xml(app.join("Info.plist"))
        .unwrap();
}

#[test]
fn cli_refuses_relative_paths_and_unknown_transports() {
    let parse = |items: &[&str]| {
        Cli::try_parse_from(std::iter::once("ios qualify").chain(items.iter().copied()))
    };
    let cli = parse(&["--app", "/a.app", "--phux", "/phux", "--out", "/tmp/out"]).unwrap();
    assert_eq!(cli.transport, "quic");
    for relative in [["--app", "a.app"], ["--phux", "phux"], ["--out", "out"]] {
        let mut items = vec!["--app", "/a.app", "--phux", "/phux", "--out", "/tmp/out"];
        let at = items.iter().position(|item| *item == relative[0]).unwrap();
        items[at + 1] = relative[1];
        assert!(
            parse(&items)
                .err()
                .unwrap()
                .to_string()
                .contains("absolute"),
            "{relative:?}"
        );
    }
    let wss = parse(&[
        "--app",
        "/a",
        "--phux",
        "/p",
        "--out",
        "/o",
        "--transport",
        "wss",
    ]);
    assert_eq!(wss.unwrap().transport, "wss");
    assert!(
        parse(&[
            "--app",
            "/a",
            "--phux",
            "/p",
            "--out",
            "/o",
            "--transport",
            "tcp"
        ])
        .is_err()
    );
    assert!(parse(&["--app", "/a", "--phux", "/p"]).is_err());
}

#[test]
fn entry_refuses_device_bundles_bad_ids_and_stale_output() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (app, phux, out) = (root.join("Rune.app"), root.join("phux"), root.join("out"));
    assert!(error(simulator_bundle_id(&app)).contains("Info.plist"));
    fs::create_dir_all(&app).unwrap();
    fs::write(app.join("Info.plist"), "not a plist").unwrap();
    assert!(simulator_bundle_id(&app).is_err());
    fs::write(app.join("Info.plist"), "<plist><array/></plist>").unwrap();
    assert!(simulator_bundle_id(&app).is_err());
    for platforms in [&["iPhoneOS"][..], &[], &["iPhoneSimulator", "iPhoneOS"]] {
        write_app(&app, BUNDLE_ID, platforms);
        assert!(error(qualify(&app, &phux, &out, "quic", false)).contains("simulator bundle"));
    }
    for id in [
        "",
        "nodots",
        "a..b",
        ".a.b",
        "a.b.",
        "a b.c",
        "a/b.c",
        "sh.phux.rune.ios\n",
    ] {
        write_app(&app, id, &["iPhoneSimulator"]);
        assert!(
            error(simulator_bundle_id(&app)).contains("bundle identifier"),
            "{id:?}"
        );
    }
    write_app(&app, "sh.phux-dev.Rune2", &["iPhoneSimulator"]);
    assert_eq!(simulator_bundle_id(&app).unwrap(), "sh.phux-dev.Rune2");
    fs::create_dir(&out).unwrap();
    fs::write(out.join("stale.json"), "{}").unwrap();
    assert!(error(qualify(&app, &phux, &out, "quic", false)).contains("must be empty"));
    assert_eq!(fs::read_dir(&out).unwrap().count(), 1);
}

#[test]
fn marker_not_in_echo_but_printf_outputs_it() {
    for marker in [MARKER.to_owned(), format!("{MARKER}_RESUMED")] {
        let command = marker_command(&marker);
        assert!(!command.contains(&marker) && !command.contains('[') && !command.contains(']'));
        let output = Command::new("/bin/sh")
            .args(["-c", &command])
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            format!("[[{marker}]]\n")
        );
    }
}

#[test]
fn uuids_are_canonical() {
    assert!(is_uuid(UDID) && is_uuid(&UDID.to_uppercase()));
    for bad in [
        "",
        "aaaaaaaabbbb4ccc8dddeeeeeeeeeeee",
        "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeeg",
        "{aaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee}",
    ] {
        assert!(!is_uuid(bad), "{bad}");
    }
}

#[test]
fn server_environment_is_new_and_never_inherits_production() {
    let dir = tempfile::tempdir().unwrap();
    let env = server_environment(dir.path()).unwrap();
    let get = |key: &str| {
        env.get(&OsString::from(key))
            .map(|v| v.to_string_lossy().into_owned())
    };
    assert!(get("PHUX_SOCKET").is_none() && get("PHUX_WS_TOKENS").is_none());
    assert_eq!(
        get("HOME").unwrap(),
        dir.path().join("home").to_string_lossy()
    );
    assert_eq!(get("PHUX_PROFILE").unwrap(), "rune-ios-qualification");
    // The fixture requires enrolled identity and bearer auth even on loopback.
    assert_eq!(get("PHUX_WS_SECURE").unwrap(), "1");
    assert!(
        server_environment(dir.path()).is_err(),
        "directories must be new"
    );
}

#[test]
fn simulator_host_strips_all_inherited_phux_and_child_env() {
    #[rustfmt::skip]
    let inherited = [("PHUX_SOCKET", "production"), ("PHUX_SOMETHING_NEW", "secret"),
        ("SIMCTL_CHILD_PHUX_SOCKET", "production"), ("DEVELOPER_DIR", "/nix/sdk"), ("PATH", "/usr/bin")]
    .map(|(k, v)| (OsString::from(k), OsString::from(v)));
    let env = host_environment(inherited);
    assert_eq!(env.keys().collect::<Vec<_>>(), [&OsString::from("PATH")]);
    let fixture = Fixture::new(|_| |_: &[String]| ok());
    assert!(
        !fixture
            .lane
            .env
            .keys()
            .any(|k| k.to_string_lossy().starts_with("PHUX_"))
    );
}

#[test]
fn external_commands_have_deadlines_and_do_not_use_shell() {
    let dir = tempfile::tempdir().unwrap();
    let file = |name: &str| fs::File::create(dir.path().join(name)).unwrap();
    let env = host_environment(std::env::vars_os());
    let started = std::time::Instant::now();
    let stalled =
        (Host::default().exec)(&args(&["/bin/sleep", "5"]), &env, 1, file("o"), file("e"));
    assert!(stalled.unwrap_err().is::<Stalled>());
    assert!(started.elapsed().as_secs() < 4);
    // An argv, never a shell line: metacharacters are plain arguments.
    let echoed = (Host::default().exec)(
        &args(&["/bin/echo", "a; false"]),
        &env,
        5,
        file("o"),
        file("e"),
    );
    assert!(echoed.unwrap());
    assert_eq!(
        fs::read_to_string(dir.path().join("o")).unwrap(),
        "a; false\n"
    );
    let failed = (Host::default().exec)(&args(&["/usr/bin/false"]), &env, 5, file("o"), file("e"));
    assert!(!failed.unwrap());
    let mut fixture = Fixture::new(|_| |_: &[String]| ok());
    fixture
        .lane
        .simctl_with(&["bootstatus", "EXACT", "-b"], 240, 1)
        .unwrap();
    assert_eq!(
        fixture.calls.borrow()[0],
        ["simctl", "bootstatus", "EXACT", "-b"]
    );
    let timing = read(&fixture.out("command-001.timing.json"));
    assert_eq!(timing["deadline_seconds"], 240);
}

#[test]
fn command_stdout_is_not_polluted_by_service_diagnostics() {
    let mut fixture = Fixture::new(|_| |_: &[String]| Reply::Out("{\"devices\":{}}".into()));
    let stdout = fixture.lane.simctl(&["list", "devices", "-j"]).unwrap();
    assert_eq!(stdout, "{\"devices\":{}}");
    assert_eq!(
        read(&fixture.out("command-001.json")),
        json!(["/usr/bin/xcrun", "simctl", "list", "devices", "-j"])
    );
    assert!(fixture.out("command-001.stderr.log").is_file());
}

#[test]
fn command_timing_records_success_and_failure_without_credential_contents() {
    let mut fixture = Fixture::new(|_| {
        let mut answers = vec![Reply::Fail, Reply::Stall, ok()].into_iter();
        move |_: &[String]| answers.next().unwrap()
    });
    let secret = args(&["/bin/true", "private-token-sentinel"]);
    fixture.lane.run(&secret, 9, None).unwrap_err();
    fixture
        .lane
        .run(&args(&["/bin/true"]), 9, None)
        .unwrap_err();
    fixture.lane.run(&args(&["/bin/true"]), 9, None).unwrap();
    let timing = |n: u32| read(&fixture.out(&format!("command-{n:03}.timing.json")));
    assert_eq!(timing(1)["succeeded"], false);
    assert_eq!(
        (
            timing(2)["succeeded"].clone(),
            timing(2)["elapsed_seconds"].clone()
        ),
        (json!(false), json!(9.0))
    );
    assert_eq!(timing(3)["succeeded"], true);
    assert!(!timing(1).to_string().contains("sentinel"));
}

#[test]
fn only_a_retried_query_survives_a_stuck_simctl_call() {
    let mut fixture = Fixture::new(|_| {
        let mut answers = vec![
            Reply::Stall,
            Reply::Out("found".into()),
            Reply::Stall,
            Reply::Fail,
        ]
        .into_iter();
        move |_: &[String]| answers.next().unwrap()
    });
    assert_eq!(
        fixture
            .lane
            .simctl_with(&["list"], 30, QUERY_ATTEMPTS)
            .unwrap(),
        "found"
    );
    assert!(
        fixture
            .lane
            .simctl(&["shutdown", UDID])
            .unwrap_err()
            .is::<Stalled>()
    );
    // A failure (not a stall) is never retried, even for a query.
    assert!(
        !fixture
            .lane
            .simctl_with(&["list"], 30, QUERY_ATTEMPTS)
            .unwrap_err()
            .is::<Stalled>()
    );
    assert_eq!(fixture.calls.borrow().len(), 4);
}

fn sleeper() -> std::process::Child {
    Command::new("/bin/sleep").arg("30").spawn().unwrap()
}

#[test]
fn cleanup_only_exact_created_udid_and_owned_server() {
    let mut fixture = Fixture::new(|_| |_: &[String]| ok());
    fixture.lane.udid = Some(UDID.to_owned());
    fixture.lane.server = Some(sleeper());
    fixture.lane.cleanup().unwrap();
    let server = fixture.lane.server.as_mut().unwrap();
    assert!(
        server.try_wait().unwrap().is_some(),
        "the owned server was stopped"
    );
    assert_eq!(
        fixture.simctl(),
        [vec!["shutdown", UDID], vec!["delete", UDID]]
    );
    assert_eq!(read(&fixture.out("cleanup.json")), json!({"errors": []}));
}

#[test]
fn cleanup_deletes_even_after_shutdown_failure() {
    let mut fixture = Fixture::new(|_| {
        let mut answers = vec![Reply::Stall, ok()].into_iter();
        move |_: &[String]| answers.next().unwrap()
    });
    fixture.lane.udid = Some(UDID.to_owned());
    assert!(error(fixture.lane.cleanup()).contains("owned simulator cleanup failed"));
    assert_eq!(fixture.verbs(), ["shutdown", "delete"]);
    assert_eq!(
        read(&fixture.out("cleanup.json"))["errors"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn no_simulator_cleanup_without_owned_creation() {
    let mut fixture = Fixture::new(|_| |_: &[String]| ok());
    fixture.lane.cleanup().unwrap();
    assert!(fixture.calls.borrow().is_empty());
}
