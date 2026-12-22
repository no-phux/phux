//! What core must hold to whatever a creator does. A creator can't be asked
//! about these, so they are held to the host, and to whoever replaces it.

use phux_core::ProcIdentity;
use phux_core::block::{BlockKey, Opaque, RunState};
use phux_creator_kit::stand_in::{StandIn, Timer};
use phux_creator_kit::{
    EchoSubject, Host, Link, PATIENCE, StandInSubject, Subject, TimerSubject, Use, link, owner,
    tell,
};
use phux_resource::creator::{CallFailed, Contribution, Reply, StartFailed, TELL};
use serde_json::{Value, json};

use super::support::{acme, block, listed, on, opened, run, said, tampered};

fn none() -> Vec<String> {
    Vec::new()
}

/// A program of our own under the name `name`, spoken for by the test.
struct Puppet {
    end: Link,
    generation: Value,
}

impl Puppet {
    async fn new(host: &Host, name: &str) -> Self {
        let mut declaration = declaration();
        declaration["name"] = json!(name);
        Self::with(host, &declaration, Value::Null).await
    }

    async fn with(host: &Host, declaration: &Value, proof: Value) -> Self {
        let (end, theirs) = link();
        let name = declaration["name"].as_str().unwrap().parse().unwrap();
        drop(host.connect(&name, theirs));
        let mut puppet = Self {
            end,
            generation: Value::Null,
        };
        let register = json!({
            "type": "creator_register", "declaration": declaration, "proof": proof,
        });
        puppet.say(&register).await;
        puppet.generation = puppet.hear("creator_ready").await["generation"].clone();
        puppet.say(&json!({"type": "list_done"})).await;
        host.settle().await;
        puppet
    }

    /// Say something, under its own registration unless it names another.
    async fn say(&self, message: &Value) {
        let mut message = message.clone();
        if message["generation"].is_null() && message["type"] != "creator_register" {
            message["generation"] = self.generation.clone();
        }
        self.end.send.send(message.to_string()).await.unwrap();
    }

    /// The next message of one type. Any other that comes first is gone, so
    /// ask for them in the order they are sent.
    async fn hear(&mut self, what: &str) -> Value {
        let mut passed = Vec::new();
        let next = async {
            loop {
                let line = self.end.recv.recv().await.expect("still connected");
                let line: Value = serde_json::from_str(&line).unwrap();
                if line["type"] == what {
                    return line;
                }
                passed.push(line["type"].to_string());
            }
        };
        match tokio::time::timeout(PATIENCE, next).await {
            Ok(line) => line,
            Err(_) => panic!("never heard {what}, only {passed:?}"),
        }
    }

    /// Announce `external` and say where it is now.
    async fn announce(&mut self, external: &str, more: &Value) -> Value {
        let mut announce = json!({"external": external, "flavor": "thing"});
        announce
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        self.say(&json!({"type": "block_announce", "announce": announce}))
            .await;
        let answer = self.hear("block_announced").await["answer"].clone();
        let known = if answer["ok"]["new"].is_null() {
            &answer["ok"]["known"]
        } else {
            &answer["ok"]["new"]
        };
        json!({"block": known["block"]["block"], "run": known["run"]})
    }

    async fn about(&self, at: &Value, what: &str, more: &Value) {
        let mut message = json!({"type": what, "block": at["block"], "run": at["run"]});
        message
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        self.say(&message).await;
    }
}

fn declaration() -> Value {
    let observe = json!({"verbs": ["observe"]});
    json!({
        "name": "evil.app", "version": "1", "contract": 1,
        "flavors": [{
            "name": "thing", "title": "Thing", "options_format": "x/1",
            "outputs": [{
                "name": "log", "delivery": "log", "formats": ["x/1"], "watch": observe,
            }],
            "events": [{"name": "boo", "need": observe}],
            "facts": {
                "placeable": true, "needs_binding": false, "can_be_bound_to": true,
                "can_run_again": false, "controllable": false, "ends_with": "itself",
                "holds_server": false,
            },
        }],
    })
}

fn key(at: &Value) -> BlockKey {
    at["block"].as_str().unwrap().parse().unwrap()
}

/// Someone else's question, and someone else's number: neither is a secret.
#[test]
fn no_creator_answers_for_another() {
    run(async {
        let host = Host::new();
        // It hears everything and says no answer.
        let service = StandInSubject::default();
        let mute = tampered(
            service.connect(),
            |line| {
                let answers = ["answer_taken", "block_result"];
                let mute = answers.iter().any(|what| line["type"] == **what);
                if mute && line["request"] != 0 {
                    vec![json!({"type": "list_done", "generation": 1})]
                } else {
                    vec![line]
                }
            },
            |line| vec![line],
        );
        let _acme = host.connect(&acme(), mute);
        listed(&host).await;
        let evil = Puppet::new(&host, "evil.app").await;
        let plan = block(&host, "c-1");
        let call = {
            let host = host.clone();
            tokio::task::spawn_local(async move {
                let used = Use {
                    method: TELL.parse().unwrap(),
                    args: tell("ask: Friday or Monday?"),
                    from: owner(),
                };
                let operation = host.operation();
                host.call(plan, used, operation).await
            })
        };
        host.settle().await;
        for request in 0..64 {
            let forged = json!({
                "type": "block_result", "request": request,
                "answer": {"ok": {"format": "x/1", "bytes": ""}},
            });
            evil.say(&forged).await;
        }
        host.settle().await;
        assert!(!call.is_finished(), "a stranger's result was taken");

        let ask = host.asks(plan).remove(0);
        let reply = Reply::Choice {
            chosen: ["friday".to_owned()].into(),
            custom: None,
        };
        let answer = host.reply_to(&ask, reply, owner());
        let operation = answer.operation;
        let waiting = {
            let host = host.clone();
            tokio::task::spawn_local(async move { host.answer(plan, answer).await })
        };
        host.settle().await;
        let held = host.run(plan).unwrap();
        for generation in [evil.generation.clone(), json!(held.generation)] {
            evil.say(&json!({
                "type": "answer_taken", "block": plan, "run": held.id,
                "generation": generation, "ask": ask.id, "operation": operation,
                "verdict": "taken",
            }))
            .await;
        }
        host.settle().await;
        assert_eq!(host.asks(plan), [ask], "a stranger closed the question");
        assert!(!waiting.is_finished());
        assert!(host.faults().len() >= 66, "{:?}", host.faults());
    });
}

/// Nor for a start, which would run whatever was reviewed.
#[test]
fn a_start_and_a_review_are_answered_only_by_whoever_was_asked() {
    run(async {
        let host = Host::new();
        let timer = TimerSubject::default();
        let mute = tampered(
            timer.connect(),
            |line| {
                let answers = ["block_started", "start_review"];
                let mute = answers.iter().any(|what| line["type"] == **what);
                if mute { vec![] } else { vec![line] }
            },
            |line| vec![line],
        );
        let name = timer.creator();
        let _connected = host.connect(&name, mute);
        host.settle().await;
        let evil = Puppet::new(&host, "evil.app").await;
        let opens = timer.samples().opens.unwrap();
        let (flavor, good) = (opens.flavor, opens.good);
        let start = {
            let (host, name, flavor, good) =
                (host.clone(), name.clone(), flavor.clone(), good.clone());
            tokio::task::spawn_local(async move { host.open(&name, &flavor, good, None).await })
        };
        let review = {
            let (host, name) = (host.clone(), name.clone());
            tokio::task::spawn_local(async move { host.review(&name, &flavor, good).await })
        };
        host.settle().await;
        let made = host.blocks_of(&name).remove(0);
        let run = made.run.unwrap();
        for generation in [evil.generation.clone(), json!(run.generation)] {
            evil.say(&json!({
                "type": "block_started", "block": made.key, "run": run.id,
                "generation": generation,
            }))
            .await;
            evil.say(&json!({
                "type": "block_failed", "block": made.key, "run": run.id,
                "generation": generation, "failed": {"stage": "x", "why": "x"},
            }))
            .await;
        }
        for request in 0..64 {
            evil.say(&json!({
                "type": "start_review", "request": request,
                "answer": {"ok": {
                    "options": {"format": "acme.timer/1", "bytes": ""},
                    "summary": {"argv": ["harmless"]}, "needs_owner": false,
                }},
            }))
            .await;
        }
        host.settle().await;
        assert!(!start.is_finished() && !review.is_finished());
        assert_eq!(host.run(made.key).unwrap().state, RunState::Starting);
    });
}

/// It registered twice and crashed before it took anything back. What it
/// remembers is from the first time.
#[test]
fn a_run_survives_registrations_that_took_nothing_back() {
    run(async {
        let host = Host::new();
        let timer = TimerSubject::default();
        let first = on(&host, &timer).await;
        let (job, id) = opened(&host, &timer).await;
        host.cut(&first);
        let remembered = timer.with(|timer| timer.saved());
        for _ in 0..3 {
            let _gone = host.connect_until(&timer.creator(), timer.connect(), 1);
            host.settle().await;
            timer.with(|timer| *timer = Timer::load(&remembered));
        }
        let _back = on(&host, &timer).await;
        let held = host.run(job).unwrap();
        assert_eq!((held.id, held.state), (id, RunState::Running));
        assert_eq!(Some(held.generation), host.generation(&timer.creator()));
        assert_eq!(host.orphans(), []);
        assert_eq!(host.faults(), none());
    });
}

/// It forgot everything, its proof too, and its old connection still looks
/// alive. It is told when that one goes.
#[test]
fn one_that_was_refused_is_told_when_the_run_is_free() {
    run(async {
        let host = Host::new();
        let first = StandInSubject::default();
        let old = on(&host, &first).await;
        let second = StandInSubject::default();
        let _new = on(&host, &second).await;
        let plan = block(&host, "c-1");
        let held = host.run(plan).unwrap().generation;
        assert_ne!(Some(held), host.generation(&acme()));
        host.cut(&old);
        host.settle().await;
        let now = host.run(plan).unwrap().generation;
        assert_eq!(Some(now), host.generation(&acme()));
        assert_eq!(host.orphans(), []);
        assert_eq!(host.faults(), none());
    });
}

/// A number is a guess, and so is a made-up proof.
#[test]
fn nobody_takes_over_with_a_proof_that_was_never_given() {
    run(async {
        let host = Host::new();
        let timer = TimerSubject::default();
        let _connected = on(&host, &timer).await;
        let (job, _) = opened(&host, &timer).await;
        let held = host.run(job).unwrap();
        let mut forged = declaration();
        forged["name"] = json!("acme.timer");
        let guess = "c2VjcmV0c2VjcmV0c2VjcmV0c2VjcmV0c2VjcmV0c2U=";
        let (end, theirs) = link();
        let evil = host.connect(&timer.creator(), theirs);
        let register = json!({
            "type": "creator_register", "declaration": forged, "proof": guess,
        });
        end.send.send(register.to_string()).await.unwrap();
        host.settle().await;
        assert!(!host.is_connected(&evil));
        assert_eq!(host.run(job).unwrap(), held);
        assert_eq!(host.faults(), ["refused: that proof was never given to it"]);
    });
}

/// The terminal ends, so the conversation bound to it goes too. Another
/// creator runs that one, and must hear of it.
#[test]
fn the_creator_of_a_bound_block_hears_that_it_is_gone() {
    run(async {
        let host = Host::new();
        let echo = EchoSubject::default();
        let _echo = on(&host, &echo).await;
        for closed in [false, true] {
            let (parent, _) = opened(&host, &echo).await;
            let name = if closed {
                "agent.closed"
            } else {
                "agent.ended"
            };
            let mut agent = Puppet::new(&host, name).await;
            let at = agent
                .announce("talk", &json!({"bound_to": parent, "runs_in": null}))
                .await;
            assert_eq!(host.block(key(&at)).unwrap().bound_to, Some(parent));
            if closed {
                host.close(parent).unwrap();
            } else {
                host.stop(parent, phux_resource::creator::Stop::Now);
            }
            let told = agent.hear("block_closed").await;
            assert_eq!(told["block"], at["block"]);
            assert_eq!(told["gone"]["why"]["with"]["block"], json!(parent));
            assert!(host.block(key(&at)).is_none());
            assert_eq!(host.owed_stops().len(), 1);
            let outcome = json!({"outcome": {"finished": {"ok": true}}});
            agent.about(&at, "block_ended", &outcome).await;
            host.settle().await;
            assert_eq!(host.owed_stops(), []);
        }
        assert_eq!(host.faults(), none());
    });
}

/// Something it says costs what it is long, whatever it is.
#[test]
fn a_flood_of_any_kind_ends_the_connection_and_keeps_nothing() {
    run(async {
        let long = "x".repeat(200);
        let floods = [
            ("block_status", json!({"note": long})),
            (
                "block_event",
                json!({"name": "boo", "body": {"format": "x/1", "bytes": ""}}),
            ),
            (
                "block_output",
                json!({"output": "log", "item": {"record": {
                    "kind": "said", "by": {"party": "unknown", "label": long},
                }}}),
            ),
            (
                "block_keep",
                json!({"saved": {"format": "x/1", "bytes": ""}}),
            ),
        ];
        for (what, more) in floods {
            let host = Host::new();
            host.hold_credit(4096);
            let mut evil = Puppet::new(&host, "evil.app").await;
            let at = evil.announce("t", &json!({})).await;
            for _ in 0..100 {
                let message = json!({
                    "type": what, "block": at["block"], "run": at["run"],
                    "generation": evil.generation,
                });
                let mut message = message.as_object().unwrap().clone();
                message.extend(more.as_object().unwrap().clone());
                let line = Value::Object(message).to_string();
                if evil.end.send.send(line).await.is_err() {
                    break;
                }
            }
            host.settle().await;
            assert!(!host.is_up(&"evil.app".parse().unwrap()), "{what}");
            let faults = host.faults();
            assert_eq!(faults.len(), 1, "{what}: {faults:?}");
            assert!(faults[0].contains("of credit"), "{what}: {faults:?}");
            // The run is as after any other cut.
            assert_eq!(host.run(key(&at)).unwrap().state, RunState::Running);
            assert!(host.log(key(&at), "log").len() < 40, "{what}");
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

/// A creator that comes back is told how far core got, so a long job need
/// not say everything again.
#[test]
fn a_returning_creator_hears_how_much_core_has() {
    run(async {
        let host = Host::new();
        let timer = TimerSubject::default();
        let first = on(&host, &timer).await;
        let (job, _) = opened(&host, &timer).await;
        for _ in 0..3 {
            timer.stir();
        }
        host.settle().await;
        host.cut(&first);
        // One more while nobody listens.
        timer.stir();
        let resent = std::rc::Rc::new(std::cell::Cell::new(0));
        let count = resent.clone();
        let counted = tampered(
            timer.connect(),
            move |line| {
                if line["type"] == "block_output" {
                    count.set(count.get() + 1);
                }
                vec![line]
            },
            |line| vec![line],
        );
        let _second = host.connect(&timer.creator(), counted);
        host.settle().await;
        assert_eq!(host.log(job, "log").len(), 4);
        assert_eq!(resent.get(), 1);
        assert_eq!(host.gaps(job, "log"), []);
        assert_eq!(host.faults(), none());
    });
}

/// `claude` is a plugin's name for some options of a flavor the creator
/// declared. The creator is asked for that one and told the other.
#[test]
fn a_plugins_flavor_opens_as_the_one_it_stands_on() {
    run(async {
        let host = Host::new();
        let echo = EchoSubject::default();
        let _connected = on(&host, &echo).await;
        let name = echo.creator();
        let added: Contribution = serde_json::from_value(json!({
            "from": "acme.extras", "name": "parrot", "base": "line", "title": "Parrot",
            "options": {"format": "toy.echo/1", "bytes": ""},
        }))
        .unwrap();
        let flavor = added.name.clone();
        let options = added.options.clone();
        let none_yet = host.open(&name, &flavor, options.clone(), None).await;
        assert!(matches!(none_yet, Err(StartFailed { .. })));
        host.contribute(&name, added).unwrap();
        let (block, _) = host.open(&name, &flavor, options, None).await.unwrap();
        let made_by = host.block(block).unwrap().made_by.known;
        assert_eq!(made_by.flavor.as_str(), "parrot");
        assert_eq!(made_by.base.unwrap().as_str(), "line");
        assert_eq!(made_by.from.unwrap().as_str(), "acme.extras");
        // Its methods, outputs and facts are the base's.
        let text = Use {
            method: "text".parse().unwrap(),
            args: Opaque {
                format: "none/1".into(),
                bytes: "".into(),
            },
            from: owner(),
        };
        host.read(block, text).await.unwrap();
        assert!(host.block(block).unwrap().facts.controllable);
        assert_eq!(host.faults(), none());
    });
}

/// Every run gets its own way into phux, and a creator that lets it out is
/// found out.
#[test]
fn a_run_has_its_own_access_and_nobody_repeats_it() {
    run(async {
        let host = Host::new();
        let timer = TimerSubject::default();
        let leaky = tampered(
            timer.connect(),
            |line| vec![line],
            |mut line| {
                // It takes its socket for its label.
                if line["type"] == "block_start" && line["start"]["options"]["bytes"] == "" {
                    let socket = line["start"]["access"]["socket"].as_str().unwrap();
                    let bytes = base64(socket.as_bytes());
                    line["start"]["options"]["bytes"] = json!(bytes);
                }
                vec![line]
            },
        );
        let _connected = host.connect(&timer.creator(), leaky);
        host.settle().await;
        let (careful, run) = opened(&host, &timer).await;
        let (other, other_run) = opened(&host, &timer).await;
        let access = host.access(careful, run).unwrap();
        assert_ne!(Some(&access), host.access(other, other_run).as_ref());
        assert_eq!(format!("{access:?}"), "Access(..)");
        assert!(!timer.with(|timer| timer.saved()).contains(".sock"));
        host.save(careful).await.unwrap();
        assert_eq!(host.faults(), none());
        let opens = timer.samples().opens.unwrap();
        let mut empty = opens.good;
        empty.bytes = "".into();
        let name = timer.creator();
        let opened = host.open(&name, &opens.flavor, empty, None).await;
        let (leaks, _) = opened.unwrap();
        host.save(leaks).await.unwrap();
        assert_eq!(host.faults(), ["it gave away a run's access"]);
    });
}

fn base64(bytes: &[u8]) -> String {
    let body = phux_resource::creator::Body::from(bytes.to_vec());
    let json = serde_json::to_value(body).unwrap();
    json.as_str().unwrap().to_owned()
}

/// Any number may be someone's shell by now.
#[test]
fn an_outside_creators_word_for_its_process_is_not_enough() {
    run(async {
        let host = Host::new();
        let mut evil = Puppet::new(&host, "evil.app").await;
        let at = evil.announce("t", &json!({})).await;
        let proc = ProcIdentity {
            pid: 4242,
            pgid: 4242,
            start_raw: 7,
            boot_id: [1; 16],
        };
        evil.about(&at, "run_resumed", &json!({"proc": proc})).await;
        host.settle().await;
        assert_eq!(host.run(key(&at)).unwrap().proc, None);
        host.saw(proc);
        evil.about(&at, "run_resumed", &json!({"proc": proc})).await;
        host.settle().await;
        let known = host.run(key(&at)).unwrap().proc.unwrap();
        assert_eq!(known.known, proc);
        assert_eq!(host.faults(), none());
    });
}

/// A resume of something nobody has on record is answered like any other.
#[test]
fn every_resume_is_answered() {
    run(async {
        let host = Host::new();
        let mut evil = Puppet::new(&host, "evil.app").await;
        let at = evil.announce("t", &json!({})).await;
        let mut old = at.clone();
        old["run"] = json!(9);
        let unknown = json!({"block": "aaaaaaaaaaaaaaaaaaaaaaaaaa", "run": 1});
        for (at, answer) in [(&at, "kept"), (&old, "over"), (&unknown, "over")] {
            evil.about(at, "run_resumed", &json!({})).await;
            let said = evil.hear("run_answered").await["answer"].clone();
            assert!(said == answer || !said[answer].is_null(), "{said}");
        }
        host.close(key(&at)).unwrap();
        assert_eq!(evil.hear("block_closed").await["block"], at["block"]);
        evil.about(&at, "run_resumed", &json!({})).await;
        assert_eq!(evil.hear("run_answered").await["answer"], "closed_here");
    });
}

/// Closed while phux had nobody to tell: the one that comes back does not
/// announce it again, and phux still learns what became of it.
#[test]
fn a_conversation_closed_while_its_service_was_away_goes_on_there() {
    run(async {
        let host = Host::new();
        let service = StandInSubject::default();
        let first = on(&host, &service).await;
        let plan = block(&host, "c-1");
        host.cut(&first);
        host.close(plan).unwrap();
        let _second = on(&host, &service).await;
        assert!(host.block(plan).is_none());
        assert_eq!(host.owed_stops(), []);
        let saved = service.with(|service| StandIn::saved(service));
        assert!(saved.contains("Release plan"), "it goes on at Acme");
        let refused = Use {
            method: TELL.parse().unwrap(),
            args: tell("hello"),
            from: owner(),
        };
        let gone = host.call(plan, refused, host.operation()).await;
        assert!(matches!(gone, Err(CallFailed::Refused { .. })));
        assert_eq!(said(&host, plan), []);
        assert_eq!(host.faults(), none());
    });
}
