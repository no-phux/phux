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

/// A lane whose runtime and device-type list replies are scripted; creation
/// and booting answer normally, so discovery failures never reach them.
fn discovering(
    mut runtimes: impl FnMut() -> Reply + 'static,
    mut types: impl FnMut() -> Reply + 'static,
) -> Fixture {
    Fixture::new(move |_| {
        move |argv: &[String]| match argv.get(1).map(String::as_str) {
            Some("list") if argv[2] == "runtimes" => runtimes(),
            Some("list") => types(),
            Some("create") => Reply::Out(UDID.to_owned()),
            _ => ok(),
        }
    })
}

fn list_calls(fixture: &Fixture, kind: &str) -> usize {
    fixture
        .simctl()
        .iter()
        .filter(|argv| argv[0] == "list" && argv[1] == kind)
        .count()
}

#[test]
fn cold_discovery_retries_each_stalled_list_once_before_creating() {
    let (runtimes, types) = lists();
    let mut runtime_answers = vec![Reply::Stall, Reply::Out(runtimes)].into_iter();
    let mut type_answers = vec![Reply::Stall, Reply::Out(types)].into_iter();
    let mut fixture = discovering(
        move || runtime_answers.next().unwrap(),
        move || type_answers.next().unwrap(),
    );
    fixture.lane.create_simulator().unwrap();
    assert_eq!(fixture.lane.udid.as_deref(), Some(UDID));
    assert_eq!(
        fixture.verbs()[..5],
        ["list", "list", "list", "list", "create"]
    );
    assert_eq!(fixture.verbs()[5], "bootstatus");
    // The retried queries keep their original argv and per-attempt cap:
    // the cold runtimes query 60s, the warm devicetypes query 30s.
    let simctl = fixture.simctl();
    assert_eq!(simctl[0], ["list", "runtimes", "-j"]);
    assert_eq!(simctl[1], ["list", "runtimes", "-j"]);
    assert_eq!(simctl[2], ["list", "devicetypes", "-j"]);
    assert_eq!(simctl[3], ["list", "devicetypes", "-j"]);
    for (command, cap) in [(1, COLD_QUERY_SECS), (2, COLD_QUERY_SECS), (3, 30), (4, 30)] {
        let timing = read(&fixture.out(&format!("command-{command:03}.timing.json")));
        assert_eq!(timing["deadline_seconds"], cap, "command-{command}");
    }
    assert_eq!(
        fixture
            .verbs()
            .iter()
            .filter(|verb| *verb == "create")
            .count(),
        1
    );
}

#[test]
fn cold_discovery_stops_after_query_attempts_for_each_stalled_list() {
    let (runtimes, types) = lists();
    for stalled in ["runtimes", "devicetypes"] {
        let runtime = runtimes.clone();
        let types = types.clone();
        let mut fixture = discovering(
            move || {
                if stalled == "runtimes" {
                    Reply::Stall
                } else {
                    Reply::Out(runtime.clone())
                }
            },
            move || {
                if stalled == "devicetypes" {
                    Reply::Stall
                } else {
                    Reply::Out(types.clone())
                }
            },
        );
        let error = fixture.lane.create_simulator().unwrap_err();
        assert!(error.is::<Stalled>(), "{stalled}");
        assert!(fixture.lane.udid.is_none(), "{stalled}");
        let untouched = usize::from(stalled != "runtimes");
        assert_eq!(list_calls(&fixture, stalled), QUERY_ATTEMPTS as usize);
        assert_eq!(
            list_calls(
                &fixture,
                if stalled == "runtimes" {
                    "devicetypes"
                } else {
                    "runtimes"
                }
            ),
            untouched
        );
        assert!(
            !fixture
                .verbs()
                .iter()
                .any(|verb| verb == "create" || verb == "delete")
        );
        let simctl = fixture.simctl();
        for command in 1..=3 + untouched {
            let timing = read(&fixture.out(&format!("command-{command:03}.timing.json")));
            let cap = if simctl[command - 1][1] == "runtimes" {
                COLD_QUERY_SECS
            } else {
                30
            };
            assert_eq!(timing["deadline_seconds"], cap, "command-{command}");
        }
    }
}

#[test]
fn cold_discovery_fails_at_once_on_nonzero_exit_or_malformed_json() {
    let (runtimes, types) = lists();
    for (query, kind) in [
        ("runtimes", "nonzero"),
        ("runtimes", "malformed"),
        ("devicetypes", "nonzero"),
        ("devicetypes", "malformed"),
    ] {
        let runtime = runtimes.clone();
        let types = types.clone();
        let mut fixture = discovering(
            move || {
                if query != "runtimes" {
                    return Reply::Out(runtime.clone());
                }
                match kind {
                    "nonzero" => Reply::Fail,
                    _ => Reply::Out("not json".into()),
                }
            },
            move || {
                if query != "devicetypes" {
                    return Reply::Out(types.clone());
                }
                match kind {
                    "nonzero" => Reply::Fail,
                    _ => Reply::Out("not json".into()),
                }
            },
        );
        let error = fixture.lane.create_simulator().unwrap_err();
        assert!(!error.is::<Stalled>(), "{query} {kind}");
        assert_eq!(list_calls(&fixture, query), 1, "{query} {kind}");
        assert!(fixture.lane.udid.is_none(), "{query} {kind}");
        assert!(
            !fixture
                .verbs()
                .iter()
                .any(|verb| verb == "create" || verb == "delete")
        );
    }
}

#[test]
fn boot_and_readiness_are_one_owned_operation_before_settling() {
    let mut fixture = booting(ok, "AAAAAAAA-BBBB-4CCC-8DDD-EEEEEEEEEEEE\n");
    fixture.lane.create_simulator().unwrap();
    let verbs = fixture.verbs();
    assert_eq!(verbs[..4], ["list", "list", "create", "bootstatus"]);
    assert_eq!(verbs[4..8], ["spawn", "spawn", "spawn", "install"]);
    assert!(verbs[8..].iter().all(|verb| verb == "spawn"));
    assert_eq!(fixture.simctl()[7][1], UDID);
    assert_eq!(
        read(&fixture.out("command-008.timing.json"))["deadline_seconds"],
        120
    );
    let boot = read(&fixture.out("settle.json"));
    let installed = read(&fixture.out("settle-installed.json"));
    assert_eq!(installed["settled"], true);
    assert!(installed["elapsed_seconds"].as_f64().unwrap() >= INSTALLED_WINDOW);
    assert_eq!(
        installed["budget_seconds"].as_f64().unwrap(),
        SETTLE_BUDGET - boot["elapsed_seconds"].as_f64().unwrap()
    );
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
    assert!(
        fixture
            .lane
            .settle(SETTLE_BUDGET, "settle.json", 0.0)
            .unwrap()
    );
    let record = read(&fixture.out("settle.json"));
    assert_eq!(record["query_seconds"], json!([40.0, 3.0, 1.0, 0.5, 1.5]));
    assert_eq!(record["settled"], true);
    assert_eq!(fixture.calls.borrow()[0][4..], ["launchctl", "list"]);
}

#[test]
fn a_second_stall_after_three_prompt_replies_restarts_the_installed_window() {
    let mut fixture = Fixture::new(|_| |_: &[String]| ok());
    let mut delays = [9.0, 1.0, 1.0, 1.0, 8.0].into_iter();
    let clock = fixture.now.clone();
    fixture.lane.host.exec = Box::new(move |_, _, _, _, _| {
        clock.set(clock.get() + delays.next().unwrap_or(1.0));
        Ok(true)
    });
    fixture.lane.udid = Some(UDID.to_owned());
    assert!(
        fixture
            .lane
            .settle(SETTLE_BUDGET, "after.json", INSTALLED_WINDOW)
            .unwrap()
    );
    // The second stall ends at 24s. After a 1s pause, eight 1s probes
    // separated by seven pauses span the full 15s window.
    let record = read(&fixture.out("after.json"));
    assert_eq!(record["elapsed_seconds"], 40.0);
}

#[test]
fn settle_is_bounded_and_not_fatal_when_the_simulator_stays_slow() {
    let mut fixture = Fixture::new(|_| |_: &[String]| Reply::Stall);
    fixture.lane.udid = Some(UDID.to_owned());
    assert!(
        !fixture
            .lane
            .settle(SETTLE_BUDGET, "settle.json", INSTALLED_WINDOW)
            .unwrap()
    );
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
    assert!(
        fixture
            .lane
            .settle(SETTLE_BUDGET, "settle.json", INSTALLED_WINDOW)
            .is_err()
    );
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
    assert_eq!(simctl[0], ["get_app_container", UDID, BUNDLE_ID, "data"]);
    assert_eq!(
        read(&fixture.out("command-001.timing.json"))["deadline_seconds"],
        CONTAINER_TIMEOUT
    );
    let launch = &simctl[1];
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
    assert_eq!(fixture.simctl().len(), 2);
}

#[test]
fn opencode_launch_uses_only_its_owned_simulator_and_private_pairing_fixture() {
    let mut fixture = launching(None);
    let configuration = json!({"pairing_link": "private-never-in-argv"});
    let prompt = "open this conversation";
    let question = "ask a qualification question";
    fixture.lane.udid = None;
    assert!(
        fixture
            .lane
            .launch_opencode(&configuration, "@31", prompt, question)
            .is_err()
    );
    assert!(fixture.simctl().is_empty());

    fixture.lane.udid = Some(UDID.to_owned());
    let pid = fixture
        .lane
        .launch_opencode(&configuration, "@31", prompt, question)
        .unwrap();
    assert_eq!(pid, 123);
    let simctl = fixture.simctl();
    assert_eq!(simctl[0], ["get_app_container", UDID, BUNDLE_ID, "data"]);
    assert_eq!(
        simctl[1],
        [
            "launch",
            UDID,
            BUNDLE_ID,
            "--qualification-configuration",
            "qualification-connection.json",
            "--qualification-session",
            SESSION,
            "--qualification-opencode",
            prompt,
            "--qualification-opencode-question",
            question,
            "--qualification-opencode-agent",
            "@31",
        ]
    );
    assert!(!format!("{simctl:?}").contains("private-never-in-argv"));
    let container = fixture.documents();
    let secret = container.join("Documents/qualification-connection.json");
    assert_eq!(
        fs::metadata(&secret).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(read(&secret), configuration);
    let lab = container.join("Library/Application Support/phux/config.toml");
    assert_eq!(
        fs::read_to_string(lab).unwrap(),
        "[labs]\nopencode-timeline = true\n"
    );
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
fn require_alive_retries_a_stalled_ps_query() {
    let mut attempts = 0;
    let process = format!("/Devices/{UDID}/data/Phux Rune.app/Phux Rune");
    let mut fixture = Fixture::new(move |_| {
        let process = process.clone();
        move |_: &[String]| {
            attempts += 1;
            if attempts == 1 {
                Reply::Stall
            } else {
                Reply::Out(process.clone())
            }
        }
    });
    fixture.lane.udid = Some(UDID.to_owned());
    fixture.lane.require_alive(123).unwrap();
    assert_eq!(fixture.calls.borrow().len(), 2);
}

#[test]
fn container_setup_rejects_empty_relative_and_missing_paths_without_launching() {
    for container in ["", "relative/container", "/nonexistent/container"] {
        let mut fixture = launching(Some(container));
        assert!(error(fixture.lane.launch(&json!({}))).contains("app data container"));
        assert_eq!(fixture.verbs(), ["get_app_container"]);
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
