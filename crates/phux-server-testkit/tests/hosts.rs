//! The rig of several hosts, with a host that only repeats what it hears.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    reason = "integration tests"
)]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

use phux_server_testkit::hosts::{Dial, Home, Hosts, Link, Started, Starter};
use phux_server_testkit::{WIRE_RECV_TIMEOUT, run_local};

/// A host that answers each line with its directory and the line, and
/// remembers in a file what it was told.
struct Echo {
    heard: Rc<RefCell<Vec<String>>>,
}

struct EchoHost {
    serve: JoinHandle<()>,
    dials: Vec<Dial>,
}

impl Starter for Echo {
    type Running = EchoHost;

    async fn start(&self, name: &str, home: &Home, dials: &[Dial]) -> Started<EchoHost> {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        let memory = home.dir().join("memory");
        let heard = Rc::clone(&self.heard);
        let name = name.to_owned();
        let serve = tokio::task::spawn_local(async move {
            let mut each = tokio::task::JoinSet::new();
            while let Ok((stream, _)) = listener.accept().await {
                let (memory, heard, name) = (memory.clone(), Rc::clone(&heard), name.clone());
                each.spawn_local(async move {
                    let (says, mut answers) = stream.into_split();
                    let mut lines = BufReader::new(says).lines();
                    while let Ok(Some(line)) = lines.next_line().await {
                        heard.borrow_mut().push(line.clone());
                        let before = std::fs::read_to_string(&memory).unwrap_or_default();
                        std::fs::write(&memory, format!("{before}{line} ")).unwrap();
                        let answer = format!("{name} {before}{line}\n");
                        if answers.write_all(answer.as_bytes()).await.is_err() {
                            break;
                        }
                    }
                });
            }
        });
        Started {
            running: EchoHost {
                serve,
                dials: dials.to_vec(),
            },
            takes_links_at: Some(at),
        }
    }

    async fn stop(&self, running: EchoHost) {
        running.serve.abort();
        let _ = running.serve.await;
    }
}

async fn hub_and_edge() -> (Hosts<Echo>, Rc<RefCell<Vec<String>>>) {
    let heard = Rc::new(RefCell::new(Vec::new()));
    let echo = Echo {
        heard: Rc::clone(&heard),
    };
    let hosts = Hosts::start(echo, &[("edge", &[]), ("hub", &["edge"])]).await;
    (hosts, heard)
}

/// A connection the hub makes by its link.
async fn dial(link: &Link) -> BufReader<TcpStream> {
    BufReader::new(TcpStream::connect(link.addr()).await.unwrap())
}

async fn say(to: &mut BufReader<TcpStream>, line: &str) {
    to.write_all(format!("{line}\n").as_bytes()).await.unwrap();
}

/// The next line, or `None` when the connection is over.
async fn hear(from: &mut BufReader<TcpStream>) -> Option<String> {
    let mut line = String::new();
    let read = tokio::time::timeout(WIRE_RECV_TIMEOUT, from.read_line(&mut line));
    match read.await.expect("no answer and no end") {
        Ok(1..) => Some(line.trim_end().to_owned()),
        Ok(0) | Err(_) => None,
    }
}

async fn ask(to: &mut BufReader<TcpStream>, line: &str) -> Option<String> {
    say(to, line).await;
    hear(to).await
}

#[test]
fn a_cut_link_ends_what_is_connected_and_carries_nothing_until_restored() {
    run_local(async {
        let (hosts, heard) = hub_and_edge().await;
        let link = hosts.link("hub", "edge");
        assert_eq!(hosts.running("hub").dials[0].at, link.addr());
        let mut open = dial(link).await;
        assert_eq!(ask(&mut open, "a").await, Some("edge a".to_owned()));
        link.cut();
        assert_eq!(hear(&mut open).await, None);
        let mut refused = dial(link).await;
        let _ = refused.write_all(b"b\n").await;
        assert_eq!(hear(&mut refused).await, None);
        link.restore();
        let mut again = dial(link).await;
        assert_eq!(ask(&mut again, "c").await, Some("edge a c".to_owned()));
        assert_eq!(*heard.borrow(), ["a", "c"]);
        assert_eq!(link.connections(), 2);
        // Or both at once.
        link.flap();
        assert_eq!(hear(&mut again).await, None);
        assert_eq!(
            ask(&mut dial(link).await, "d").await,
            Some("edge a c d".to_owned())
        );
        link.connected(3).await;
        hosts.shutdown().await;
    });
}

#[test]
fn a_lost_reply_was_still_done() {
    run_local(async {
        let (hosts, heard) = hub_and_edge().await;
        let link = hosts.link("hub", "edge");
        let mut open = dial(link).await;
        assert_eq!(ask(&mut open, "a").await, Some("edge a".to_owned()));
        link.lose_replies();
        say(&mut open, "b").await;
        link.reply_lost().await;
        assert_eq!(*heard.borrow(), ["a", "b"]);
        // It asks again on a new connection, as a real one must.
        link.flap();
        assert_eq!(hear(&mut open).await, None, "a reply came through");
        assert_eq!(
            ask(&mut dial(link).await, "b").await,
            Some("edge a b b".to_owned())
        );
        // And the next loss is counted from nothing.
        link.lose_replies();
        let again = tokio::time::timeout(Duration::from_millis(50), link.reply_lost());
        assert!(again.await.is_err());
        hosts.shutdown().await;
    });
}

#[test]
fn a_slow_link_keeps_the_order() {
    run_local(async {
        let (hosts, _) = hub_and_edge().await;
        let link = hosts.link("hub", "edge");
        let mut open = dial(link).await;
        let wait = Duration::from_millis(80);
        link.delay(wait);
        let start = Instant::now();
        say(&mut open, "a").await;
        tokio::time::sleep(wait / 8).await;
        link.delay(Duration::ZERO);
        say(&mut open, "b").await;
        assert_eq!(hear(&mut open).await, Some("edge a".to_owned()));
        assert!(start.elapsed() >= wait, "{:?}", start.elapsed());
        assert_eq!(hear(&mut open).await, Some("edge a b".to_owned()));
        hosts.shutdown().await;
    });
}

#[test]
fn a_restarted_host_remembers_and_another_machine_does_not() {
    run_local(async {
        let (mut hosts, _) = hub_and_edge().await;
        let first = hosts.home("edge").clone();
        let mut open = dial(hosts.link("hub", "edge")).await;
        assert_eq!(ask(&mut open, "a").await, Some("edge a".to_owned()));
        hosts.stop("edge").await;
        assert_eq!(hear(&mut open).await, None);
        // Nobody answers for it, and the dialing host keeps its address.
        let at = hosts.link("hub", "edge").addr();
        assert_eq!(hear(&mut dial(hosts.link("hub", "edge")).await).await, None);
        hosts.resume("edge").await;
        assert_eq!(hosts.link("hub", "edge").addr(), at);
        assert_eq!(*hosts.home("edge"), first);
        let mut open = dial(hosts.link("hub", "edge")).await;
        assert_eq!(ask(&mut open, "b").await, Some("edge a b".to_owned()));
        hosts.restart("edge").await;
        assert_eq!(hear(&mut open).await, None);

        let old = hosts.replace("edge").await;
        assert_eq!(old, first);
        assert_ne!(*hosts.home("edge"), first);
        let mut open = dial(hosts.link("hub", "edge")).await;
        assert_eq!(ask(&mut open, "c").await, Some("edge c".to_owned()));
        let kept = std::fs::read_to_string(old.dir().join("memory")).unwrap();
        assert_eq!(kept, "a b ");
        // One that was stopped can be replaced as well.
        hosts.stop("edge").await;
        hosts.replace("edge").await;
        hosts.shutdown().await;
    });
}

#[test]
fn two_hosts_can_dial_each_other_and_a_third() {
    run_local(async {
        let echo = Echo {
            heard: Rc::default(),
        };
        let hosts: &[(&str, &[&str])] = &[("a", &["b"]), ("b", &["a", "c"]), ("c", &[])];
        let hosts = Hosts::start(echo, hosts).await;
        for (from, to) in [("a", "b"), ("b", "a"), ("b", "c")] {
            let mut open = dial(hosts.link(from, to)).await;
            assert_eq!(ask(&mut open, from).await, Some(format!("{to} {from}")));
        }
        // Cutting one way leaves the other.
        hosts.link("a", "b").cut();
        assert!(
            ask(&mut dial(hosts.link("b", "a")).await, "x")
                .await
                .is_some()
        );
        let mut buffer = Vec::new();
        let mut cut = TcpStream::connect(hosts.link("a", "b").addr())
            .await
            .unwrap();
        assert_eq!(cut.read_to_end(&mut buffer).await.unwrap_or(0), 0);
        let names = ["a", "b", "c"].map(|name| hosts.home(name).socket());
        assert!(names.iter().all(|path| path.as_os_str().len() < 100));
        assert_ne!(names[0], names[1]);
        hosts.shutdown().await;
    });
}
