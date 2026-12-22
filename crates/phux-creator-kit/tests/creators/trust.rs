//! What core must hold to whatever a creator does. A creator can't be asked
//! about these, so they are held to the host, and to whoever replaces it.

use phux_core::block::RunState;
use phux_creator_kit::stand_in::{StandIn, Timer};
use phux_creator_kit::{
    EchoSubject, Host, StandInSubject, Subject, Tap, TimerSubject, Trouble, Use, link, owner, tell,
};
use phux_resource::creator::{AnswerVerdict, CallFailed, Reply, TELL};
use serde_json::json;

use super::puppet::{Puppet, declaration, key, none};
use super::support::{acme, block, listed, on, opened, run, said, tampered};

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
            let tap = Tap::default();
            tap.trouble(Trouble::After(1));
            let _gone = host.connect(&timer.creator(), tap.connect(timer.connect()));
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
            host.settle().await;
            assert_eq!(host.owed_stops().len(), 1);
            let outcome = json!({"outcome": {"finished": {"ok": true}}});
            agent.about(&at, "block_ended", &outcome).await;
            host.settle().await;
            assert_eq!(host.owed_stops(), []);
        }
        assert_eq!(host.faults(), none());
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

/// A client lists what can be talked to by this one fact, so what does not
/// say it can't surprise anyone with a question.
#[test]
fn only_what_says_it_converses_may_ask() {
    run(async {
        let host = Host::new();
        let mut silent = declaration();
        silent["flavors"][0]["facts"]["converses"] = json!(false);
        let mut silent = Puppet::with(&host, &silent, json!(null)).await;
        let at = silent.announce("t", &json!({})).await;
        let ask = json!({"id": "q", "revision": 1, "title": "?", "form": "confirm"});
        silent.about(&at, "block_ask", &ask).await;
        let refused = silent.hear("refused").await;
        assert_eq!(refused["what"], "block_ask");
        assert_eq!(
            (&refused["block"], &refused["run"]),
            (&at["block"], &at["run"])
        );
        assert_eq!(host.asks(key(&at)), []);
    });
}

/// Another instance is offered what nobody holds. That it has none of it says
/// nothing about whoever is only away for a moment.
#[test]
fn a_newcomer_does_not_lose_what_was_never_its_own() {
    run(async {
        let host = Host::new();
        let timer = TimerSubject::default();
        let first = on(&host, &timer).await;
        let (job, _) = opened(&host, &timer).await;
        host.cut(&first);
        let newcomer = TimerSubject::default();
        let _other = on(&host, &newcomer).await;
        assert_eq!(host.run(job).unwrap().state, RunState::Running);
        let _back = on(&host, &timer).await;
        assert_eq!(host.orphans(), []);
        assert_eq!(host.faults(), none());
    });
}

/// The words are for people. What to do about it is in the code.
#[test]
fn a_creator_whose_proof_is_unknown_is_told_to_start_fresh() {
    run(async {
        let host = Host::new();
        let (mut end, theirs) = link();
        let _connected = host.connect(&"evil.app".parse().unwrap(), theirs);
        let guess = "c2VjcmV0c2VjcmV0c2VjcmV0c2VjcmV0c2VjcmV0c2U=";
        let register = json!({
            "type": "creator_register", "declaration": declaration(), "proof": guess,
        });
        end.send.send(register.to_string()).await.unwrap();
        let line = end.recv.recv().await.unwrap();
        let line: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(
            (&line["type"], &line["code"]),
            (&json!("creator_refused"), &json!("proof"))
        );
    });
}

/// Nothing was taken back by the registrations in between, so what they
/// were offered is offered again. After its list is done it is lost, and may
/// still be taken back.
#[test]
fn a_successor_is_offered_the_runs_of_its_whole_line() {
    run(async {
        let host = Host::new();
        let mut first = Puppet::new(&host, "evil.app").await;
        let at = first.announce("t", &json!({})).await;
        let mut last = first.again(&host).await;
        for _ in 0..2 {
            last = last.again(&host).await;
            let offered = last.ready["runs"].as_array().unwrap();
            assert_eq!(offered.len(), 1);
            assert_eq!(offered[0]["block"]["block"], at["block"]);
        }
        assert_eq!(host.run(key(&at)).unwrap().state, RunState::Lost);
        last.about(&at, "run_resumed", &json!({})).await;
        assert!(last.hear("run_answered").await["answer"]["kept"].is_object());
        assert_eq!(host.run(key(&at)).unwrap().state, RunState::Running);
        assert_eq!(
            first.hear("creator_replaced").await["type"],
            "creator_replaced"
        );
    });
}

/// It was told, and the connection broke before it answered.
#[test]
fn a_stop_nobody_answered_is_said_again() {
    run(async {
        let host = Host::new();
        let mut first = Puppet::new(&host, "evil.app").await;
        let at = first.announce("t", &json!({})).await;
        host.close(key(&at)).unwrap();
        first.hear("block_closed").await;
        let mut second = first.again(&host).await;
        assert_eq!(host.owed_stops().len(), 1);
        // It was said while the list was still to come.
        let mut third = second.again(&host).await;
        for puppet in [&mut second, &mut third] {
            let told = puppet.hear("block_closed").await;
            assert_eq!(told["block"], at["block"]);
            assert_eq!(told["generation"], puppet.generation);
        }
        let outcome = json!({"outcome": {"finished": {"ok": true}}});
        third.about(&at, "block_ended", &outcome).await;
        host.settle().await;
        assert_eq!(host.owed_stops(), []);
        let mut fourth = third.again(&host).await;
        host.settle().await;
        let mut rest = Vec::new();
        while let Ok(line) = fourth.end.recv.try_recv() {
            rest.push(line);
        }
        assert!(
            !rest.iter().any(|line| line.contains("block_closed")),
            "{rest:?}"
        );
    });
}

/// The right connection, under a registration that is not its own.
#[test]
fn a_verdict_under_another_registration_settles_nothing() {
    run(async {
        let host = Host::new();
        let mut agent = Puppet::new(&host, "evil.app").await;
        let at = agent.announce("t", &json!({})).await;
        let ask = json!({
            "id": "q", "revision": 1, "title": "?", "form": "confirm", "answerable": true,
        });
        agent.about(&at, "block_ask", &ask).await;
        host.settle().await;
        let ask = host.asks(key(&at)).remove(0);
        let answer = host.reply_to(&ask, Reply::Confirm(true), owner());
        let waiting = {
            let (host, block) = (host.clone(), key(&at));
            tokio::task::spawn_local(async move { host.answer(block, answer).await })
        };
        let given = agent.hear("block_answer").await;
        let mut verdict = json!({
            "ask": "q", "operation": given["answer"]["operation"], "verdict": "taken",
            "generation": 99,
        });
        agent.about(&at, "answer_taken", &verdict).await;
        host.settle().await;
        assert!(!waiting.is_finished());
        assert_eq!(host.asks(key(&at)).len(), 1);
        verdict["generation"] = agent.generation.clone();
        agent.about(&at, "answer_taken", &verdict).await;
        assert_eq!(waiting.await.unwrap(), AnswerVerdict::Taken);
    });
}
