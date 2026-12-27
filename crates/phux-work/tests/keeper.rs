//! The keeper is the store's only writer, and every caller goes through it.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "assertions in an integration test"
)]

use std::collections::BTreeSet;
use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use phux_work::{
    AddObjective, Client, Endpoint, Error, KeeperExit, ListFilter, ObjectiveState, OperationId,
    StateEdit, run_keeper,
};

fn endpoint(root: &Path) -> Endpoint {
    Endpoint::new(&root.join("state"), &root.join("run"))
}

fn add(repo: &str, title: &str) -> AddObjective {
    AddObjective {
        repo: repo.to_owned(),
        title: title.to_owned(),
        description: String::new(),
        operation_id: OperationId::generate().expect("id"),
        actor: "tester".to_owned(),
    }
}

fn wait_for_socket(endpoint: &Endpoint) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while UnixStream::connect(&endpoint.socket).is_err() {
        assert!(Instant::now() < deadline, "keeper never bound its socket");
        thread::sleep(Duration::from_millis(5));
    }
}

type Keeper = thread::JoinHandle<Result<KeeperExit, Error>>;

/// A keeper serving a fresh store, its socket bound; it exits after `idle`.
fn start_keeper(idle: Duration) -> (tempfile::TempDir, Endpoint, Keeper) {
    let root = tempfile::tempdir().expect("tempdir");
    let endpoint = endpoint(root.path());
    let keeper = {
        let endpoint = endpoint.clone();
        thread::spawn(move || run_keeper(&endpoint, idle))
    };
    wait_for_socket(&endpoint);
    (root, endpoint, keeper)
}

#[test]
fn concurrent_callers_share_one_keeper_and_lose_nothing() {
    let (_root, endpoint, keeper) = start_keeper(Duration::from_millis(500));

    let callers: Vec<_> = (0..16)
        .map(|index| {
            let client = Client::new(endpoint.clone(), None);
            thread::spawn(move || client.add(add("phux", &format!("task-{index}"))))
        })
        .collect();
    for caller in callers {
        caller.join().expect("join").expect("add");
    }
    let client = Client::new(endpoint.clone(), None);
    let tasks = client
        .list(ListFilter {
            repo: Some("phux".to_owned()),
            archived: false,
        })
        .expect("list");
    let numbers: BTreeSet<_> = tasks.iter().map(|task| task.alias.number).collect();
    assert_eq!(numbers, (1..=16).collect());

    assert_eq!(
        keeper.join().expect("join").expect("keeper"),
        KeeperExit::Idle
    );
    assert!(
        !endpoint.socket.exists(),
        "an idle keeper removes its socket"
    );
}

#[test]
fn a_second_keeper_for_the_same_store_steps_aside() {
    let (_root, endpoint, first) = start_keeper(Duration::from_millis(500));
    let second = run_keeper(&endpoint, Duration::from_secs(30)).expect("second");
    assert_eq!(second, KeeperExit::AlreadyRunning);
    assert!(
        endpoint.socket.exists(),
        "the serving keeper keeps its socket"
    );
    assert_eq!(
        first.join().expect("join").expect("first"),
        KeeperExit::Idle
    );
}

#[test]
fn a_request_from_another_build_retires_the_keeper() {
    let (_root, endpoint, keeper) = start_keeper(Duration::from_secs(30));
    let mut stream = UnixStream::connect(&endpoint.socket).expect("connect");
    stream
        .write_all(
            b"{\"build\":\"0.0.0-other\",\"request\":{\"op\":\"unknown_future_operation\",\"shape\":[1,2,3]}}\n",
        )
        .expect("write");
    let mut reply = String::new();
    BufReader::new(&stream).read_line(&mut reply).expect("read");
    let reply: serde_json::Value = serde_json::from_str(&reply).expect("json");
    assert_eq!(reply["result"], "fault");
    assert_eq!(reply["value"]["kind"], "stale");
    assert_eq!(
        keeper.join().expect("join").expect("keeper"),
        KeeperExit::Stale
    );
}

/// By the time a caller hears that a keeper is leaving, its socket is gone, so
/// the next connection can only reach the new one. A request it had not read
/// is told the same instead of being dropped.
#[test]
fn a_leaving_keeper_takes_no_more_requests_and_drops_none() {
    for _ in 0..20 {
        let (_root, endpoint, keeper) = start_keeper(Duration::from_secs(60));
        let mut other = UnixStream::connect(&endpoint.socket).expect("connect");
        let mut queued = UnixStream::connect(&endpoint.socket).expect("connect");
        let request = r#"{"build":"BUILD","request":{"op":"open_runs"}}"#;
        for (stream, build) in [(&mut queued, "yet another"), (&mut other, "another")] {
            writeln!(stream, "{}", request.replace("BUILD", build)).expect("send");
        }
        let mut answer = String::new();
        BufReader::new(&other).read_line(&mut answer).expect("read");
        assert!(answer.contains("stale"), "{answer}");
        assert!(
            UnixStream::connect(&endpoint.socket).is_err(),
            "still there"
        );
        let mut answer = String::new();
        BufReader::new(&queued)
            .read_line(&mut answer)
            .expect("read");
        assert!(answer.contains("stale"), "{answer:?}");
        assert_eq!(
            keeper.join().expect("keeper").expect("exit"),
            KeeperExit::Stale
        );
    }
}

#[test]
fn fenced_leases_cross_the_keeper_without_losing_mutation_preconditions() {
    use phux_work::{ClaimFilter, ClaimOutcome, ReleaseClaim, RenewClaim, TakeClaim};
    let (_root, endpoint, keeper) = start_keeper(Duration::from_millis(500));
    let client = Client::new(endpoint, None);
    let request = TakeClaim {
        holder: "pi@749".into(),
        paths: vec!["/r/a".into(), "/r/b".into()],
        exclusive: true,
        ttl_secs: 600,
        note: "keeper regression".into(),
    };
    let ClaimOutcome::Granted(first) = client.take_claim(request.clone()).expect("take") else {
        panic!("free")
    };
    let fence = first[0].fence;
    assert_eq!(first[1].fence, fence);
    assert!(matches!(
        client.take_claim(request.clone()).expect("repeat"),
        ClaimOutcome::Conflict(_)
    ));
    let renewed = client
        .renew_claim(RenewClaim {
            holder: "@749".into(),
            fence,
            ttl_secs: 1200,
        })
        .expect("renew");
    assert_eq!(renewed.len(), 2);
    let missing = client.renew_claim(RenewClaim {
        holder: "@730".into(),
        fence,
        ttl_secs: 1200,
    });
    assert!(matches!(missing, Err(Error::NoClaim { fence: other }) if other == fence));
    let cleanup = ReleaseClaim {
        holder: "@749".into(),
        fence,
    };
    assert_eq!(client.release_claim(cleanup.clone()).expect("release"), 2);
    let ClaimOutcome::Granted(next) = client.take_claim(request).expect("reacquire") else {
        panic!("released")
    };
    assert!(next[0].fence > fence);
    assert_eq!(client.release_claim(cleanup).expect("stale cleanup"), 0);
    assert_eq!(client.claims(ClaimFilter::default()).expect("live"), next);
    keeper.join().expect("join").expect("keeper");
}

#[test]
fn the_keeper_stays_up_while_work_is_open_and_exits_once_it_is_not() {
    let idle = Duration::from_millis(300);
    let (_root, endpoint, keeper) = start_keeper(idle);
    let client = Client::new(endpoint.clone(), None);
    let added = client.add(add("phux", "open")).expect("add");
    client
        .record_state(StateEdit {
            alias: added.objective.alias.clone(),
            state: ObjectiveState::Working,
            expected_revision: added.objective.revision,
            operation_id: OperationId::generate().expect("id"),
            actor: "tester".to_owned(),
            event_kind: None,
        })
        .expect("working");
    thread::sleep(idle + Duration::from_millis(200));
    assert!(
        endpoint.socket.exists(),
        "a working task keeps the keeper up"
    );
    assert_eq!(
        client
            .show(added.objective.alias.clone())
            .expect("show")
            .state,
        ObjectiveState::Working
    );
    let shown = client.show(added.objective.alias).expect("show");
    client
        .record_state(StateEdit {
            alias: shown.alias,
            state: ObjectiveState::DoneUnchecked,
            expected_revision: shown.revision,
            operation_id: OperationId::generate().expect("id"),
            actor: "tester".to_owned(),
            event_kind: Some("done_unchecked".to_owned()),
        })
        .expect("done");
    assert_eq!(
        keeper.join().expect("join").expect("keeper"),
        KeeperExit::Idle
    );
}

#[test]
fn without_a_launcher_a_missing_keeper_is_an_error() {
    let root = tempfile::tempdir().expect("tempdir");
    let client = Client::new(endpoint(root.path()), None);
    let result = client.list(ListFilter {
        repo: None,
        archived: false,
    });
    assert!(matches!(result, Err(Error::Keeper(_))), "{result:?}");
}

#[test]
fn open_work_does_not_hold_a_keeper_whose_server_is_gone() {
    let root = tempfile::tempdir().expect("tempdir");
    let endpoint = endpoint(root.path());
    let server_alive = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let keeper = {
        let endpoint = endpoint.clone();
        let alive = server_alive.clone();
        thread::spawn(move || {
            phux_work::run_keeper_with(
                &endpoint,
                Duration::from_millis(200),
                || {},
                move || alive.load(std::sync::atomic::Ordering::SeqCst),
            )
        })
    };
    wait_for_socket(&endpoint);
    let client = Client::new(endpoint, None);
    let added = client.add(add("phux", "open")).expect("add");
    client
        .record_state(StateEdit {
            alias: added.objective.alias,
            state: ObjectiveState::Working,
            expected_revision: added.objective.revision,
            operation_id: OperationId::generate().expect("id"),
            actor: "tester".to_owned(),
            event_kind: None,
        })
        .expect("working");
    thread::sleep(Duration::from_millis(400));
    assert!(
        !keeper.is_finished(),
        "open work holds a keeper while the server lives"
    );
    server_alive.store(false, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(
        keeper.join().expect("join").expect("keeper"),
        KeeperExit::Idle
    );
}

/// Ends by itself within this, long before it is idle.
fn leaves(keeper: Keeper) -> KeeperExit {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !keeper.is_finished() {
        assert!(Instant::now() < deadline, "the keeper stays");
        thread::sleep(Duration::from_millis(20));
    }
    keeper.join().expect("join").expect("keeper")
}

/// A keeper that has answered, so its store is open, and whose folder was
/// deleted then.
fn start_and_lose_the_store() -> (tempfile::TempDir, Endpoint, Keeper) {
    let (root, endpoint, keeper) = start_keeper(Duration::from_secs(600));
    let client = Client::new(endpoint.clone(), None);
    client.add(add("phux", "before")).expect("add");
    std::fs::remove_dir_all(endpoint.store.parent().expect("a folder")).expect("remove");
    (root, endpoint, keeper)
}

/// A state folder that was deleted, as by an uninstall, comes back only with a
/// store of its own.
#[test]
fn a_keeper_whose_store_is_gone_ends() {
    let (_root, endpoint, keeper) = start_and_lose_the_store();
    assert_eq!(leaves(keeper), KeeperExit::Gone);
    assert!(!endpoint.socket.exists(), "it takes its socket with it");
    assert!(!endpoint.store.exists(), "and makes nothing anew");
}

/// As after the last logout, which empties the runtime folder: nobody reaches
/// it any more, and it would keep the store from the next one.
#[test]
fn a_keeper_whose_socket_is_gone_ends_and_leaves_the_next_ones() {
    let (_root, endpoint, keeper) = start_keeper(Duration::from_secs(600));
    let client = Client::new(endpoint.clone(), None);
    client.add(add("phux", "before")).expect("add");
    std::fs::remove_file(&endpoint.socket).expect("remove");
    std::fs::write(&endpoint.socket, "of another").expect("write");
    assert_eq!(leaves(keeper), KeeperExit::Gone);
    assert!(endpoint.socket.exists(), "that one was not its own");
    let next = run_keeper(&endpoint, Duration::from_millis(50));
    assert_eq!(next.expect("the store is free"), KeeperExit::Idle);
}

/// What it would write is lost, so it carries nothing out.
#[test]
fn a_keeper_whose_store_is_gone_takes_no_request() {
    let (_root, endpoint, keeper) = start_and_lose_the_store();
    let added = Client::new(endpoint, None).add(add("phux", "lost"));
    assert!(added.is_err(), "{added:?}");
    assert_eq!(leaves(keeper), KeeperExit::Gone);
}

/// Its folder went while the caller was still writing: it is told to ask the
/// next keeper, and not that it is done.
#[test]
fn a_request_that_is_carried_out_too_late_is_not_answered_as_done() {
    let (_root, endpoint, keeper) = start_keeper(Duration::from_secs(600));
    let client = Client::new(endpoint.clone(), None);
    client.add(add("phux", "before")).expect("add");
    let mut stream = UnixStream::connect(&endpoint.socket).expect("connect");
    writeln!(stream, "nonsense").expect("send");
    let refused: serde_json::Value = serde_json::from_reader(BufReader::new(stream)).expect("json");
    let build = refused["value"]["keeper"].as_str().expect("its build");
    let mut slow = UnixStream::connect(&endpoint.socket).expect("connect");
    thread::sleep(Duration::from_millis(300));
    std::fs::remove_dir_all(endpoint.store.parent().expect("a folder")).expect("remove");
    writeln!(
        slow,
        r#"{{"build":"{build}","request":{{"op":"open_runs"}}}}"#
    )
    .expect("send");
    let mut answer = String::new();
    BufReader::new(&slow).read_line(&mut answer).expect("read");
    assert!(answer.contains("stale"), "{answer}");
    assert_eq!(leaves(keeper), KeeperExit::Gone);
}
