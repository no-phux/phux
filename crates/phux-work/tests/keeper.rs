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

use phux_work::{Client, Endpoint, Error, KeeperExit, OperationId, ReadMail, SendMail, run_keeper};

fn endpoint(root: &Path) -> Endpoint {
    Endpoint::new(&root.join("state"), &root.join("run"))
}

fn mail(body: &str) -> SendMail {
    SendMail {
        thread: "tests".to_owned(),
        from: "tester".to_owned(),
        to: vec!["@7".to_owned()],
        body: body.to_owned(),
        operation_id: OperationId::generate().expect("id"),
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
            thread::spawn(move || client.send_mail(mail(&format!("{index}"))))
        })
        .collect();
    for caller in callers {
        caller.join().expect("join").expect("send");
    }
    let client = Client::new(endpoint.clone(), None);
    let all = client
        .read_mail(ReadMail {
            reader: "@7".to_owned(),
            thread: None,
            all: true,
            mark_read: false,
            limit: 0,
        })
        .expect("read");
    let said: BTreeSet<_> = all.into_iter().map(|mail| mail.body).collect();
    assert_eq!(said, (0..16).map(|index| index.to_string()).collect());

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
        let request = r#"{"build":"BUILD","request":{"op":"claims"}}"#;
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
fn without_a_launcher_a_missing_keeper_is_an_error() {
    let root = tempfile::tempdir().expect("tempdir");
    let client = Client::new(endpoint(root.path()), None);
    let result = client.claims(phux_work::ClaimFilter::default());
    assert!(matches!(result, Err(Error::Keeper(_))), "{result:?}");
}
