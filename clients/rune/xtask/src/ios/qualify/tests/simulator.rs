//! The owned simulator: choosing a runtime, booting, settling, launching,
//! and asking the host whether the app still runs.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::process::Command;

use serde_json::json;

use super::super::lane::*;
use super::super::reports::SESSION;
use super::super::simulator::*;
use super::lane::args;
use super::{Fixture, Reply, UDID, alive, error, ok, read};

#[test]
fn selects_only_runtime_supported_device_not_newer_incompatible_phone() {
    let phone =
        |id: &str, name: &str| json!({"identifier": id, "name": name, "productFamily": "iPhone"});
    let types = json!([phone("17", "iPhone 17"), phone("duo", "iPhone Duo"),
        {"identifier": "pad", "name": "iPad", "productFamily": "iPad"}]);
    let runtime = |version: &str, device: &serde_json::Value| {
        json!({"identifier": format!("com.apple.iOS-{}", version.replace('.', "-")), "version": version,
            "isAvailable": true, "supportedDeviceTypes": [device]})
    };
    let mut runtimes = json!([
        runtime("27.1", &types[1]),
        runtime("27.0", &types[0]),
        runtime("25.0", &types[0]),
        runtime("26.0", &types[2])
    ]);
    let pair = |runtimes: &serde_json::Value| {
        let runtimes: Vec<Runtime> = serde_json::from_value(runtimes.clone()).unwrap();
        let types: Vec<DeviceType> = serde_json::from_value(types.clone()).unwrap();
        simulator_pair(&runtimes, &types)
    };
    assert_eq!(pair(&runtimes).unwrap(), ["com.apple.iOS-27-0", "17"]);
    assert_eq!(
        pair(&json!([runtimes[0]])).unwrap(),
        ["com.apple.iOS-27-1", "duo"]
    );
    runtimes[1]["isAvailable"] = false.into();
    assert_eq!(pair(&runtimes).unwrap(), ["com.apple.iOS-27-1", "duo"]);
    assert!(pair(&json!([])).is_err());
    assert!(pair(&json!([runtimes[2], runtimes[3]])).is_err());
}

fn lists() -> (String, String) {
    let device = json!({"identifier": "com.apple.iPhone-17", "name": "iPhone 17", "productFamily": "iPhone"});
    let runtime = json!({"identifier": "com.apple.iOS-26-0", "version": "26.0", "isAvailable": true,
        "supportedDeviceTypes": [device]});
    (
        json!({"runtimes": [runtime]}).to_string(),
        json!({"devicetypes": [device]}).to_string(),
    )
}

fn booting(boot: impl Fn() -> Reply + 'static, created: &'static str) -> Fixture {
    Fixture::new(move |_| {
        let (runtimes, types) = lists();
        move |argv: &[String]| match argv.get(1).map(String::as_str) {
            Some("list") if argv[2] == "runtimes" => Reply::Out(runtimes.clone()),
            Some("list") => Reply::Out(types.clone()),
            Some("create") => Reply::Out(created.to_owned()),
            Some("bootstatus") => boot(),
            _ => ok(),
        }
    })
}

#[test]
fn boot_and_readiness_are_one_owned_operation_before_settling() {
    let mut fixture = booting(ok, "AAAAAAAA-BBBB-4CCC-8DDD-EEEEEEEEEEEE\n");
    fixture.lane.create_simulator().unwrap();
    let verbs = fixture.verbs();
    assert_eq!(verbs[..4], ["list", "list", "create", "bootstatus"]);
    assert!(verbs[4..].iter().all(|verb| verb == "spawn"));
    assert_eq!(fixture.simctl()[3], ["bootstatus", UDID, "-b"]);
    assert_eq!(
        read(&fixture.out("command-004.timing.json"))["deadline_seconds"],
        240
    );
    assert_eq!(fixture.lane.udid.as_deref(), Some(UDID));
    let record = read(&fixture.out("simulator.json"));
    assert_eq!(
        record,
        json!({"udid": UDID, "runtime": "com.apple.iOS-26-0", "device_type": "com.apple.iPhone-17"})
    );
    assert!(fixture.simctl()[2][1].starts_with("Rune qualification "));
}

#[test]
fn boot_timeout_and_nonzero_exit_propagate_once_without_launch_or_retry() {
    for boot in [(|| Reply::Stall) as fn() -> Reply, || Reply::Fail] {
        let mut fixture = booting(boot, UDID);
        assert!(fixture.lane.create_simulator().is_err());
        assert_eq!(fixture.verbs(), ["list", "list", "create", "bootstatus"]);
        // The created simulator is still owned, so cleanup deletes it.
        assert_eq!(fixture.lane.udid.as_deref(), Some(UDID));
    }
}

#[test]
fn creation_receipt_failure_still_cleans_only_the_created_simulator() {
    let mut fixture = booting(ok, "AAAAAAAA-BBBB-4CCC-8DDD-EEEEEEEEEEEE\n");
    // Break only this receipt, not the directory used for cleanup commands.
    fs::create_dir(fixture.out("simulator.json")).unwrap();
    let result = super::super::supervise(&mut fixture.lane, Lane::create_simulator);
    let failure = result.unwrap_err();
    assert_eq!(
        failure.downcast_ref::<std::io::Error>().unwrap().kind(),
        std::io::ErrorKind::IsADirectory
    );
    assert_eq!(fixture.lane.udid.as_deref(), Some(UDID));
    let calls = fixture.simctl();
    assert_eq!(fixture.verbs()[..3], ["list", "list", "create"]);
    assert!(!fixture.verbs().iter().any(|verb| verb == "bootstatus"));
    let teardown: Vec<_> = calls
        .iter()
        .filter(|call| matches!(call[0].as_str(), "shutdown" | "delete"))
        .cloned()
        .collect();
    assert_eq!(teardown, [vec!["shutdown", UDID], vec!["delete", UDID]]);
    assert_eq!(read(&fixture.out("cleanup.json")), json!({"errors": []}));
    assert!(fixture.out("command-004.timing.json").is_file());
}

#[test]
fn creation_timing_receipt_failure_still_cleans_the_created_uuid() {
    let mut fixture = booting(ok, "AAAAAAAA-BBBB-4CCC-8DDD-EEEEEEEEEEEE\n");
    fs::create_dir(fixture.out("command-003.timing.json")).unwrap();
    let failure = super::super::supervise(&mut fixture.lane, Lane::create_simulator).unwrap_err();
    assert_eq!(
        failure.downcast_ref::<std::io::Error>().unwrap().kind(),
        std::io::ErrorKind::IsADirectory
    );
    assert_eq!(fixture.lane.udid.as_deref(), Some(UDID));
    let calls = fixture.simctl();
    let teardown: Vec<_> = calls
        .iter()
        .filter(|call| matches!(call[0].as_str(), "shutdown" | "delete"))
        .cloned()
        .collect();
    assert_eq!(teardown, [vec!["shutdown", UDID], vec!["delete", UDID]]);
    assert!(!fixture.verbs().iter().any(|verb| verb == "bootstatus"));
    assert_eq!(read(&fixture.out("cleanup.json")), json!({"errors": []}));
}

#[test]
fn failed_timing_receipt_never_adopts_malformed_creation_output() {
    for created in [
        "",
        "other-device",
        "../aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee",
    ] {
        let mut fixture = booting(ok, created);
        fs::create_dir(fixture.out("command-003.timing.json")).unwrap();
        let failure =
            super::super::supervise(&mut fixture.lane, Lane::create_simulator).unwrap_err();
        assert_eq!(
            failure.downcast_ref::<std::io::Error>().unwrap().kind(),
            std::io::ErrorKind::IsADirectory
        );
        assert!(fixture.lane.udid.is_none());
        assert_eq!(fixture.verbs(), ["list", "list", "create"]);
        assert_eq!(read(&fixture.out("cleanup.json")), json!({"errors": []}));
    }
}

#[test]
fn failed_creation_with_uuid_stdout_cannot_authorize_cleanup() {
    let mut fixture = booting(ok, UDID);
    let mut exec = std::mem::replace(
        &mut fixture.lane.host.exec,
        Box::new(|_, _, _, _, _| Ok(true)),
    );
    fixture.lane.host.exec = Box::new(move |argv, env, secs, out, err| {
        let succeeded = exec(argv, env, secs, out, err)?;
        Ok(succeeded && argv.get(2).is_none_or(|verb| verb != "create"))
    });
    let failure = super::super::supervise(&mut fixture.lane, Lane::create_simulator).unwrap_err();
    assert!(failure.to_string().contains("failed"));
    assert!(fixture.lane.udid.is_none());
    assert_eq!(fixture.verbs(), ["list", "list", "create"]);
    assert_eq!(read(&fixture.out("cleanup.json")), json!({"errors": []}));
}

#[test]
fn failed_creation_cannot_adopt_boot_or_delete_an_unowned_device() {
    for created in [
        "",
        "Unable to create device",
        "../aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee",
    ] {
        let mut fixture = booting(ok, created);
        assert!(fixture.lane.create_simulator().is_err());
        assert!(fixture.lane.udid.is_none());
        fixture.lane.cleanup().unwrap();
        assert_eq!(fixture.verbs(), ["list", "list", "create"]);
    }
}

#[test]
fn settle_waits_for_consecutive_prompt_answers_after_a_slow_boot() {
    let mut fixture = Fixture::new(|_| |_: &[String]| ok());
    let mut delays = vec![40.0, 3.0, 1.0, 0.5, 1.5].into_iter();
    let (calls, clock) = (fixture.calls.clone(), fixture.now.clone());
    fixture.lane.host.exec = Box::new(move |argv, _, _, _, _| {
        calls.borrow_mut().push(argv.to_vec());
        clock.set(clock.get() + delays.next().unwrap());
        Ok(true)
    });
    fixture.lane.udid = Some(UDID.to_owned());
    assert!(fixture.lane.settle().unwrap());
    let record = read(&fixture.out("settle.json"));
    assert_eq!(record["query_seconds"], json!([40.0, 3.0, 1.0, 0.5, 1.5]));
    assert_eq!(record["settled"], true);
    assert_eq!(fixture.calls.borrow()[0][4..], ["launchctl", "list"]);
}

#[test]
fn settle_is_bounded_and_not_fatal_when_the_simulator_stays_slow() {
    let mut fixture = Fixture::new(|_| |_: &[String]| Reply::Stall);
    fixture.lane.udid = Some(UDID.to_owned());
    assert!(!fixture.lane.settle().unwrap());
    let record = read(&fixture.out("settle.json"));
    assert_eq!(record["settled"], false);
    assert!(record["elapsed_seconds"].as_f64().unwrap() <= SETTLE_BUDGET + 31.0);
    assert!(
        record["query_seconds"]
            .as_array()
            .unwrap()
            .iter()
            .all(serde_json::Value::is_null)
    );
    // A real failure, not slowness, still propagates.
    let mut fixture = Fixture::new(|_| |_: &[String]| Reply::Fail);
    fixture.lane.udid = Some(UDID.to_owned());
    assert!(fixture.lane.settle().is_err());
}

/// A lane whose app container is `container`, or else the fixture's own
/// documents directory.
fn launching(container: Option<&'static str>) -> Fixture {
    let mut fixture = Fixture::new(move |documents| {
        let own = || documents.to_string_lossy().into_owned() + "\n";
        let container = container.map_or_else(own, str::to_owned);
        move |argv: &[String]| match argv.get(1).map(String::as_str) {
            Some("get_app_container") => Reply::Out(container.clone()),
            Some("launch") => Reply::Out(format!("{BUNDLE_ID}: 123\n")),
            _ => alive(argv).unwrap_or_else(ok),
        }
    });
    fixture.lane.udid = Some(UDID.to_owned());
    fixture
}

#[test]
fn launch_arguments_and_live_process_check() {
    let mut fixture = launching(None);
    let configuration = json!({"pairing_link": "private-never-in-argv"});
    assert_eq!(fixture.lane.launch(&configuration).unwrap(), 123);
    let simctl = fixture.simctl();
    assert_eq!(simctl[1], ["get_app_container", UDID, BUNDLE_ID, "data"]);
    assert_eq!(
        read(&fixture.out("command-002.timing.json"))["deadline_seconds"],
        CONTAINER_TIMEOUT
    );
    let launch = &simctl[2];
    for flag in [
        "--qualification-input",
        "--qualification-configuration",
        "--qualification-marker",
    ] {
        assert!(launch.iter().any(|a| a == flag), "{flag}");
    }
    assert!(!launch.iter().any(|a| a == "--terminate-running-process"));
    assert!(!format!("{simctl:?}").contains("private-never-in-argv"));
    let session = launch
        .iter()
        .position(|a| a == "--qualification-session")
        .unwrap();
    assert_eq!(launch[session + 1], SESSION);
    let secret = fixture
        .documents()
        .join("Documents/qualification-connection.json");
    assert_eq!(
        fs::metadata(&secret).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(super::read(&secret), configuration);
    assert_eq!(
        (
            fixture.lane.diagnostic_pid,
            fixture.lane.diagnostic_prefixes.clone()
        ),
        (Some(123), vec![""])
    );
    // Liveness asks the host for the app's process, never the simulator.
    fixture.lane.require_alive(123).unwrap();
    assert_eq!(
        fixture.calls.borrow().last().unwrap(),
        &args(&["/bin/ps", "-o", "comm=", "-p", "123"])
    );
    assert_eq!(fixture.simctl().len(), 3);
}

#[test]
fn require_alive_names_only_the_owned_simulators_app() {
    let other = format!(
        "/Devices/{}/data/Rune.app/Rune",
        "AAAAAAAA-0000-4CCC-8DDD-EEEEEEEEEEEE"
    );
    for answer in [
        String::new(),
        other,
        "/RuntimeRoot/Applications/Preferences.app/Preferences".into(),
    ] {
        let mut fixture = Fixture::new(move |_| move |_: &[String]| Reply::Out(answer.clone()));
        fixture.lane.udid = Some(UDID.to_owned());
        assert!(error(fixture.lane.require_alive(123)).contains("PID 123 exited"));
    }
}

#[test]
fn container_setup_rejects_empty_relative_and_missing_paths_without_launching() {
    for container in ["", "relative/container", "/nonexistent/container"] {
        let mut fixture = launching(Some(container));
        assert!(error(fixture.lane.launch(&json!({}))).contains("app data container"));
        assert_eq!(fixture.verbs(), ["install", "get_app_container"]);
        assert!(fixture.lane.documents.is_none());
    }
}

#[test]
fn a_stuck_container_lookup_is_retried_then_gives_up() {
    let mut fixture = Fixture::new(|_| {
        |argv: &[String]| match argv.get(1).map(String::as_str) {
            Some("get_app_container") => Reply::Stall,
            _ => ok(),
        }
    });
    fixture.lane.udid = Some(UDID.to_owned());
    assert!(fixture.lane.launch(&json!({})).unwrap_err().is::<Stalled>());
    let lookups = fixture
        .verbs()
        .iter()
        .filter(|v| *v == "get_app_container")
        .count();
    assert_eq!(lookups, CONTAINER_ATTEMPTS as usize);
}

#[test]
fn a_dead_server_fails_liveness_and_stops_cleanly() {
    let mut fixture = launching(None);
    let mut server = Command::new("/usr/bin/true").spawn().unwrap();
    server.wait().unwrap();
    fixture.lane.server = Some(server);
    assert!(error(fixture.lane.require_alive(123)).contains("isolated server exited"));
    fixture.lane.stop_server().unwrap();
}
