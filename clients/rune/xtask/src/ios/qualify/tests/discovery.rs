//! Cold runtime and device-type discovery: stalled `simctl list` queries are
//! retried under their per-attempt caps; hard failures are not.

use super::super::lane::{QUERY_ATTEMPTS, Stalled};
use super::super::simulator::*;
use super::simulator::lists;
use super::{Fixture, Reply, UDID, ok, read};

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
