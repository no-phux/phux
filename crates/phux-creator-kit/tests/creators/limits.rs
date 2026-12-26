//! How much a creator can make core keep.

use phux_core::block::RunState;
use phux_creator_kit::Host;
use serde_json::{Value, json};

use super::puppet::{Puppet, key, none};
use super::support::run;

/// Something it says costs what it is long, whatever it is, and one that is
/// not paid for is not even read.
#[test]
fn a_message_that_is_not_paid_for_ends_the_connection() {
    run(async {
        let body = json!({"format": "x/1", "bytes": ""});
        let kinds = [
            ("block_status", json!({"title": "boo"})),
            ("block_event", json!({"name": "boo", "body": body})),
            (
                "block_output",
                json!({"output": "log", "item": {"record": {"kind": "said"}}}),
            ),
            ("block_keep", json!({"saved": body})),
            (
                "block_ask",
                json!({"id": "q", "revision": 1, "title": "?", "form": "confirm"}),
            ),
        ];
        for (what, mut more) in kinds {
            let host = Host::with_credit(4096);
            let mut evil = Puppet::new(&host, "evil.app").await;
            let at = evil.announce("t", &json!({})).await;
            // Core takes each in and gives back what it cost, so as many as
            // it likes of these are fine.
            for _ in 0..40 {
                let status = json!({"note": "x".repeat(200)});
                evil.about(&at, "block_status", &status).await;
            }
            host.settle().await;
            assert_eq!(host.faults(), none());
            // The length is in a field core would only ignore.
            more["padding"] = json!("x".repeat(5000));
            evil.about(&at, what, &more).await;
            host.settle().await;
            assert!(!host.is_up(&"evil.app".parse().unwrap()), "{what}");
            let faults = host.faults();
            assert_eq!(faults.len(), 1, "{what}: {faults:?}");
            assert!(faults[0].contains("of credit"), "{what}: {faults:?}");
            // Nothing of it was kept, and the run is as after any other cut.
            let block = key(&at);
            assert_eq!(host.run(block).unwrap().state, RunState::Running);
            assert_eq!(host.status(block).title, None);
            assert!(host.events(block).is_empty() && host.asks(block).is_empty());
            assert!(host.log(block, "log").is_empty() && host.kept(block).is_none());
        }
    });
}

/// With all the credit in the world, one of each is still bounded.
#[test]
fn what_is_too_large_or_too_many_is_not_kept() {
    run(async {
        let host = Host::new();
        let mut evil = Puppet::new(&host, "evil.app").await;
        let at = evil.announce("t", &json!({})).await;
        let long = "x".repeat(300);
        let body = "A".repeat(100_000);
        let output = |item: Value| json!({"output": "log", "item": item});
        for (what, more) in [
            ("block_status", json!({"note": long})),
            ("block_status", json!({"directory": "/".repeat(5000)})),
            (
                "block_event",
                json!({"name": "boo", "body": {"format": "x/1", "bytes": body}}),
            ),
            (
                "block_output",
                output(json!({"record": {
                    "kind": "said", "by": {"party": "unknown", "label": long},
                }})),
            ),
            (
                "block_output",
                output(json!({"record": {"kind": "said", "body": body}})),
            ),
        ] {
            let before = host.faults().len();
            evil.about(&at, what, &more).await;
            host.settle().await;
            assert_eq!(host.faults().len(), before + 1, "{what}");
        }
        assert_eq!(host.log(key(&at), "log"), []);
        assert!(host.events(key(&at)).is_empty());
        for n in 0..40 {
            let ask =
                json!({"id": format!("q{n}"), "revision": 1, "title": "?", "form": "confirm"});
            evil.about(&at, "block_ask", &ask).await;
        }
        host.settle().await;
        assert_eq!(host.asks(key(&at)).len(), 32);
        evil.say(&json!({"type": "block_announce", "announce": {
            "external": "u", "flavor": "thing", "name": long,
        }}))
        .await;
        host.settle().await;
        assert_eq!(host.blocks_of(&"evil.app".parse().unwrap()).len(), 1);
    });
}

/// A log keeps its newest records, and says how many there were.
#[test]
fn a_log_forgets_its_oldest_records_first() {
    run(async {
        let host = Host::new();
        let mut evil = Puppet::new(&host, "evil.app").await;
        let at = evil.announce("t", &json!({})).await;
        let body = "A".repeat(80_000);
        for n in 1..=100 {
            let record = json!({"kind": "x", "source_seq": n, "body": body});
            let more = json!({"output": "log", "item": {"record": record}});
            evil.about(&at, "block_output", &more).await;
        }
        host.settle().await;
        let log = host.log(key(&at), "log");
        assert!((50..100).contains(&log.len()), "{}", log.len());
        assert_eq!(log.last().unwrap().seq, 100);
        assert_eq!(log[0].seq, 101 - log.len() as u64);
        assert_eq!(host.faults(), none());
    });
}

/// A skipped number is a lost record, and is shown as one.
#[test]
fn a_jump_in_a_creators_numbers_is_a_gap() {
    run(async {
        let host = Host::new();
        let mut evil = Puppet::new(&host, "evil.app").await;
        let at = evil.announce("t", &json!({})).await;
        for n in [1, 2, 5, 5, 6] {
            let record = json!({"kind": "x", "source_seq": n});
            let more = json!({"output": "log", "item": {"record": record}});
            evil.about(&at, "block_output", &more).await;
        }
        host.settle().await;
        let seqs: Vec<_> = host.log(key(&at), "log").iter().map(|r| r.seq).collect();
        assert_eq!(seqs, [1, 2, 5, 6]);
        assert_eq!(host.gaps(key(&at), "log"), [(3, 4)]);
    });
}

/// Numbers begin at 1. One that began at 0 is told so, and no number breaks
/// the counting.
#[test]
fn a_records_number_can_not_break_the_counting() {
    run(async {
        let host = Host::new();
        let mut evil = Puppet::new(&host, "evil.app").await;
        let at = evil.announce("t", &json!({})).await;
        let number = |n: u64| {
            let record = json!({"kind": "x", "source_seq": n});
            json!({"output": "log", "item": {"record": record}})
        };
        evil.about(&at, "block_output", &number(0)).await;
        let refused = evil.hear("refused").await;
        assert!(
            refused["why"].to_string().contains("number 1, not 0"),
            "{refused}"
        );
        evil.about(&at, "block_output", &number(1)).await;
        evil.about(&at, "block_output", &number(u64::MAX)).await;
        let refused = evil.hear("refused").await;
        assert!(refused["why"].to_string().contains("far past"), "{refused}");
        // Late is still late, also after that.
        evil.about(&at, "block_output", &number(0)).await;
        evil.hear("refused").await;
        evil.about(&at, "block_output", &number(2)).await;
        host.settle().await;
        assert_eq!(host.log(key(&at), "log").len(), 2);
        assert_eq!(host.gaps(key(&at), "log"), []);
    });
}

/// An answer names the revision it is for, so an old one never meets a question
/// that is asked again.
#[test]
fn a_question_that_is_over_is_asked_again_under_a_higher_revision() {
    run(async {
        let host = Host::new();
        let mut evil = Puppet::new(&host, "evil.app").await;
        let at = evil.announce("t", &json!({})).await;
        let ask = |revision: u64| {
            json!({
                "id": "deploy", "revision": revision, "title": "?", "form": "confirm",
            })
        };
        evil.about(&at, "block_ask", &ask(3)).await;
        evil.about(&at, "block_unask", &json!({"ask": "deploy"}))
            .await;
        for old in [2, 3] {
            evil.about(&at, "block_ask", &ask(old)).await;
            let refused = evil.hear("refused").await;
            assert!(refused["why"].to_string().contains("settled"), "{refused}");
        }
        evil.about(&at, "block_ask", &ask(4)).await;
        host.settle().await;
        assert_eq!(host.asks(key(&at)).len(), 1);
    });
}

/// Many large questions are as bad as one endless one. What one of them
/// leaves behind when it closes or shrinks is free again.
#[test]
fn open_questions_are_bounded_together() {
    run(async {
        let host = Host::new();
        let mut evil = Puppet::new(&host, "evil.app").await;
        let at = evil.announce("t", &json!({})).await;
        let ask = |n: usize, revision: u64, length: usize| {
            json!({
                "id": format!("q{n}"), "revision": revision, "title": "?",
                "form": "confirm", "body": "x".repeat(length),
            })
        };
        for n in 0..32 {
            evil.about(&at, "block_ask", &ask(n, 1, 60_000)).await;
        }
        let refused = evil.hear("refused").await;
        assert_eq!(refused["what"], "block_ask");
        assert!(refused["why"].to_string().contains("together"), "{refused}");
        host.settle().await;
        let open = host.asks(key(&at)).len();
        assert_eq!(open, 17, "1 MiB holds 17 of them");
        evil.about(&at, "block_unask", &json!({"ask": "q0"})).await;
        evil.about(&at, "block_ask", &ask(40, 1, 60_000)).await;
        // A changed question takes the place of the old one. Counted beside
        // it, the first of these would not fit.
        evil.about(&at, "block_ask", &ask(1, 2, 50_000)).await;
        host.settle().await;
        let asks = host.asks(key(&at));
        assert!(asks.iter().any(|ask| ask.revision == 2), "it did not fit");
        evil.about(&at, "block_ask", &ask(1, 3, 10)).await;
        evil.about(&at, "block_ask", &ask(41, 1, 60_000)).await;
        host.settle().await;
        assert_eq!(host.asks(key(&at)).len(), open + 1);
    });
}
