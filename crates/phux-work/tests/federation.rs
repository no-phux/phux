//! A satellite's mail and claims live in its hub's store, reached through a
//! [`Gateway`] that puts everything the satellite speaks as under its name.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "assertions in an integration test"
)]

use std::os::fd::{AsFd as _, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use phux_work::federation::Gateway;
use phux_work::{
    ClaimFilter, ClaimOutcome, Client, Endpoint, Error, Exchange, OperationId, ReadMail, SendMail,
    TakeClaim, WaitMail, run_keeper,
};

/// The satellite's link to its hub, in process.
#[derive(Debug)]
struct Link(Gateway);

impl Exchange for Link {
    fn exchange(
        &self,
        line: &str,
        _reply: Duration,
        lifeline: Option<BorrowedFd<'_>>,
    ) -> Result<String, Error> {
        Ok(self.0.answer(line, lifeline))
    }
}

struct Federation {
    _root: tempfile::TempDir,
    hub: Client,
    endpoint: Endpoint,
}

impl Federation {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let endpoint = Endpoint::new(&root.path().join("state"), &root.path().join("run"));
        keeper(&endpoint);
        Self {
            hub: Client::new(endpoint.clone(), None),
            endpoint,
            _root: root,
        }
    }

    fn satellite(&self, name: &str) -> Client {
        let gateway = Gateway::new(Client::new(self.endpoint.clone(), None), name).unwrap();
        Client::remote(Arc::new(Link(gateway)))
    }
}

fn keeper(endpoint: &Endpoint) {
    let serving = endpoint.clone();
    thread::spawn(move || {
        run_keeper(&serving, Duration::from_secs(30), &|| {
            Ok(vec!["min-api".into(), "min-web".into()])
        })
        .expect("keeper")
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while UnixStream::connect(&endpoint.socket).is_err() {
        assert!(Instant::now() < deadline, "keeper never bound its socket");
        thread::sleep(Duration::from_millis(5));
    }
}

fn send(client: &Client, from: &str, to: &[&str], body: &str) -> Result<(), Error> {
    client
        .send_mail(SendMail {
            thread: "t".into(),
            from: from.into(),
            to: to.iter().map(|to| (*to).to_owned()).collect(),
            body: body.into(),
            operation_id: OperationId::generate().unwrap(),
        })
        .map(drop)
}

fn read(client: &Client, reader: &str) -> Result<Vec<phux_work::Mail>, Error> {
    client.read_mail(ReadMail {
        reader: reader.into(),
        thread: None,
        all: true,
        mark_read: false,
        limit: 0,
    })
}

fn take(client: &Client, holder: &str, path: &str) -> ClaimOutcome {
    client
        .take_claim(TakeClaim {
            holder: holder.into(),
            paths: vec![path.into()],
            exclusive: true,
            ttl_secs: 60,
            note: String::new(),
        })
        .unwrap()
}

fn holders(client: &Client) -> Vec<String> {
    let mut holders: Vec<_> = client
        .claims(ClaimFilter::default())
        .unwrap()
        .into_iter()
        .map(|claim| claim.holder)
        .collect();
    holders.sort();
    holders
}

#[test]
fn each_side_reads_the_other_by_its_own_addresses() {
    let net = Federation::new();
    let boxed = net.satellite("min-api");

    send(&boxed, "pi@3", &["hub/@749"], "tests pass in the box").unwrap();
    let mail = read(&net.hub, "@749").unwrap();
    assert_eq!(mail.len(), 1);
    assert_eq!(mail[0].from, "min-api/pi@3");
    assert_eq!(mail[0].to, ["@749"]);

    send(&net.hub, "claude@749", &["min-api/@3"], "merge it").unwrap();
    let mail = read(&boxed, "@3").unwrap();
    let bodies: Vec<_> = mail.iter().map(|mail| mail.body.as_str()).collect();
    assert_eq!(bodies, ["merge it"]);
    assert_eq!(mail[0].from, "hub/claude@749");
    assert_eq!(mail[0].to, ["@3"]);
}

#[test]
fn a_satellite_cannot_speak_as_the_hub_or_another_satellite() {
    let net = Federation::new();
    let boxed = net.satellite("min-api");
    send(&net.hub, "phall", &["@749"], "hub only").unwrap();
    for other in ["hub/@749", "min-web/@2"] {
        assert!(
            matches!(read(&boxed, other), Err(Error::InvalidText { .. })),
            "{other}"
        );
        assert!(send(&boxed, other, &["@749"], "forged").is_err(), "{other}");
    }
    assert_eq!(read(&net.hub, "@749").unwrap().len(), 1, "nothing forged");
}

#[test]
fn satellites_reach_each_other_through_the_hub() {
    let net = Federation::new();
    send(&net.satellite("min-api"), "@3", &["min-web/@2"], "rebased").unwrap();
    let mail = read(&net.satellite("min-web"), "@2").unwrap();
    assert_eq!(mail[0].from, "min-api/@3");
    assert_eq!(mail[0].to, ["@2"]);
}

#[test]
fn mail_to_a_machine_that_did_not_join_is_refused_from_either_side() {
    let net = Federation::new();
    for from in [&net.hub, &net.satellite("min-api")] {
        let refused = send(from, "@3", &["min-web/@2", "edge/@2"], "hi").unwrap_err();
        assert!(
            matches!(&refused, Error::NotJoined { address } if address == "edge/@2"),
            "{refused}"
        );
        assert!(!refused.write_outcome_unknown());
    }
    assert!(read(&net.satellite("min-web"), "@2").unwrap().is_empty());
}

#[test]
fn claims_are_shared_and_held_under_the_satellite_name() {
    let net = Federation::new();
    let boxed = net.satellite("min-api");
    assert!(matches!(
        take(&boxed, "@3", "/repo/src"),
        ClaimOutcome::Granted(_)
    ));
    let ClaimOutcome::Conflict(held) = take(&net.hub, "@749", "/repo") else {
        panic!("the box's claim blocks the hub");
    };
    assert_eq!(held[0].holder, "min-api/@3");
    assert!(matches!(
        take(&net.hub, "@749", "/other"),
        ClaimOutcome::Granted(_)
    ));
    assert_eq!(holders(&boxed), ["@3", "hub/@749"]);
    assert_eq!(holders(&net.hub), ["@749", "min-api/@3"]);
}

#[test]
fn a_wait_through_the_gateway_takes_hub_mail() {
    let net = Federation::new();
    let boxed = net.satellite("min-api");
    let waiter = thread::spawn(move || {
        boxed
            .wait_mail(WaitMail {
                reader: "@3".into(),
                timeout_ms: 30_000,
                limit: 0,
            })
            .unwrap()
    });
    thread::sleep(Duration::from_millis(300));
    send(&net.hub, "@749", &["min-api/@3"], "wake up").unwrap();
    let mail = waiter.join().unwrap();
    assert_eq!(mail[0].body, "wake up");
    assert_eq!(mail[0].from, "hub/@749");
}

/// A link whose hub goes: the answers in `loses` are lost on their way, and
/// then it is not there for as many calls as `gone` says.
#[derive(Debug)]
struct Breaks {
    link: Link,
    loses: AtomicU32,
    gone: AtomicU32,
    /// Has mail come at the hub while it is not there.
    meanwhile: Client,
}

fn one_less(of: &AtomicU32) -> bool {
    let less = |left: u32| left.checked_sub(1);
    of.try_update(Ordering::SeqCst, Ordering::SeqCst, less)
        .is_ok()
}

impl Exchange for Breaks {
    fn exchange(
        &self,
        line: &str,
        reply: Duration,
        lifeline: Option<BorrowedFd<'_>>,
    ) -> Result<String, Error> {
        if one_less(&self.loses) {
            // Nobody waits for the hub's answer any more.
            let (hung_up, _) = std::io::pipe()?;
            self.link.exchange(line, reply, Some(hung_up.as_fd()))?;
            return Err(Error::HubLost("the hub went".into()));
        }
        if one_less(&self.gone) {
            if self.gone.load(Ordering::SeqCst) == 0 {
                send(&self.meanwhile, "@749", &["min-api/@3"], "meanwhile")?;
            }
            return Err(Error::NotAsked("no hub".into()));
        }
        self.link.exchange(line, reply, lifeline)
    }
}

fn breaks(net: &Federation, loses: u32, gone: u32) -> Client {
    let gateway = Gateway::new(net.hub.clone(), "min-api").unwrap();
    Client::remote(Arc::new(Breaks {
        link: Link(gateway),
        loses: loses.into(),
        gone: gone.into(),
        meanwhile: net.hub.clone(),
    }))
}

fn wait_for(timeout_ms: u64) -> WaitMail {
    WaitMail {
        reader: "@3".into(),
        timeout_ms,
        limit: 0,
    }
}

#[test]
fn a_wait_outlasts_its_hub_and_takes_each_message_once() {
    let net = Federation::new();
    let boxed = breaks(&net, 1, 2);
    let mail = boxed.wait_mail(wait_for(30_000)).unwrap();
    let bodies: Vec<_> = mail.iter().map(|mail| mail.body.as_str()).collect();
    assert_eq!(bodies, ["meanwhile"]);
    assert!(boxed.wait_mail(wait_for(0)).unwrap().is_empty());
}

#[test]
fn a_wait_whose_hub_stays_away_ends_and_wrote_nothing() {
    let net = Federation::new();
    let began = Instant::now();
    let why = breaks(&net, 1, u32::MAX)
        .wait_mail(wait_for(1_000))
        .unwrap_err();
    assert!(matches!(why, Error::NotAsked(_)), "{why:?}");
    assert!(!why.write_outcome_unknown());
    assert!(began.elapsed() < Duration::from_secs(20));
    // A look is not kept waiting, and a write may have been done.
    let why = breaks(&net, 1, 0).wait_mail(wait_for(0)).unwrap_err();
    assert!(matches!(why, Error::HubLost(_)), "{why:?}");
    let why = send(&breaks(&net, 1, 0), "@3", &["hub/@749"], "hi").unwrap_err();
    assert!(matches!(why, Error::Keeper(_)), "{why:?}");
    assert!(why.write_outcome_unknown());
}

#[test]
fn only_mail_and_claims_cross() {
    let net = Federation::new();
    let gateway = Gateway::new(net.hub.clone(), "min-api").unwrap();
    let request = r#"{"build":"any","request":{"op":"list","repo":null,"archived":false}}"#;
    let refused = gateway.answer(request, None);
    assert!(refused.contains("bad_request"), "{refused}");
    assert!(Gateway::new(net.hub.clone(), "hub").is_err());
    assert!(Gateway::new(net.hub, "a b").is_err());
}
