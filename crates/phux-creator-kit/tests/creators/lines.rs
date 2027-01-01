//! What a creator gets back, from whom, and what it may leave unsaid.

use phux_core::block::{ActsFor, Reach, RunState};
use phux_creator_kit::{Host, StandInSubject, Subject, Tap, TimerSubject, link, owner};
use phux_resource::creator::{
    Activity, AnswerVerdict, Body, Input, InputAct, InputVerdict, Reply, StartFailed,
};
use serde_json::json;

use super::puppet::{Puppet, declaration, key, none};
use super::support::{acme, block, on, run};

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

/// What a creator said before it heard of a close arrives after it, however
/// long that takes. Only what follows its answer is said against better
/// knowledge.
#[test]
fn what_was_on_its_way_at_a_close_is_not_late() {
    run(async {
        let (tap, (ours, theirs)) = (Tap::default(), link());
        let mut core = tap.connect(theirs);
        let mut creator = ours;
        let say = |what: &str| {
            let block = "mnzgkylun5zhgaaaaaaaaaaaay";
            json!({"type": what, "block": block, "run": 1, "generation": 1}).to_string()
        };
        core.send.send(say("block_closed")).await.unwrap();
        creator.recv.recv().await.unwrap();
        for (what, late) in [
            ("block_output", 0),
            ("block_withdraw", 0),
            ("block_output", 1),
            ("block_withdraw", 1),
            ("block_status", 2),
        ] {
            creator.send.send(say(what)).await.unwrap();
            core.recv.recv().await.unwrap();
            assert_eq!(tap.late(), late, "{what}");
        }
        assert_eq!(tap.settled().len(), 1);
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

/// A program can end of what is typed into it, and the word that it took that
/// comes after the word of its end.
#[test]
fn what_became_of_input_is_heard_after_the_end() {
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
        let input = Input {
            format: "text/plain".parse().unwrap(),
            body: Body::from("exit\r"),
            operation: Some(host.operation()),
            act: InputAct::Typed,
            quiet_ms: None,
            for_reader: None,
        };
        let both =
            async { tokio::join!(host.input(key(&at), input), host.answer(key(&at), answer)) };
        let says = async {
            let typed = agent.hear("block_input").await["input"]["operation"].clone();
            let answered = agent.hear("block_answer").await["answer"]["operation"].clone();
            let ended = json!({"outcome": {"exited": {"code": 0}}});
            agent.about(&at, "block_ended", &ended).await;
            let taken = json!({"operation": typed, "verdict": "taken"});
            agent.about(&at, "input_taken", &taken).await;
            let taken = json!({"ask": "q", "operation": answered, "verdict": "taken"});
            agent.about(&at, "answer_taken", &taken).await;
        };
        let (both, ()) = tokio::join!(both, says);
        assert_eq!(both, (Ok(Some(InputVerdict::Taken)), AnswerVerdict::Taken));
        assert_eq!(host.faults(), none());
    });
}

/// A second program of the same name took the run while its owner was away.
/// The owner proves itself and has it back, and the other hears so.
#[test]
fn a_proof_takes_its_own_runs_back_from_whoever_has_them() {
    run(async {
        let host = Host::new();
        let mut pi = Puppet::new(&host, "evil.app").await;
        let at = pi.announce("t", &json!({})).await;
        let proof = pi.ready["proof"].clone();
        drop(pi);
        host.settle().await;
        let mut other = Puppet::new(&host, "evil.app").await;
        other.about(&at, "run_resumed", &json!({})).await;
        assert!(other.hear("run_answered").await["answer"]["kept"].is_object());

        let mut back = Puppet::with(&host, &declaration(), proof).await;
        let offered = back.ready["runs"].as_array().unwrap();
        assert_eq!(offered.len(), 1, "it is offered although another has it");
        back.about(&at, "run_resumed", &json!({})).await;
        assert!(back.hear("run_answered").await["answer"]["kept"].is_object());
        let lost = other.hear("run_answered").await;
        assert_eq!(
            lost["answer"]["held_elsewhere"]["generation"],
            back.generation
        );
        assert_eq!(lost["block"], at["block"]);
        assert_eq!(
            json!(host.run(key(&at)).unwrap().generation),
            back.generation
        );

        // The other way round there is no such right, nor for an announcement.
        other.about(&at, "run_resumed", &json!({})).await;
        assert!(other.hear("run_answered").await["answer"]["held_elsewhere"].is_object());
        assert_eq!(host.faults(), none());
        // And whoever only has it for now gets it when the owner leaves.
        drop(back);
        assert_eq!(other.hear("block_released").await["block"], at["block"]);
    });
}

/// Someone who only wants to rename it must not lose its status by accident.
#[test]
fn announcing_again_changes_only_what_it_says() {
    run(async {
        let host = Host::new();
        let mut agent = Puppet::new(&host, "evil.app").await;
        let full = json!({
            "name": "One", "reach": "granted", "acts_for": "shared",
            "status": {"activity": "working"},
        });
        let at = agent.announce("t", &full).await;
        let block = key(&at);
        agent.announce("t", &json!({"name": "Two"})).await;
        let row = host.block(block).unwrap();
        assert_eq!(row.name.as_deref(), Some("Two"));
        assert_eq!(
            (row.reach, row.acts_for),
            (Reach::Granted, ActsFor::Shared.into())
        );
        assert_eq!(host.status(block).activity, Activity::Working);
        agent.announce("t", &json!({})).await;
        assert_eq!(host.block(block).unwrap().name.as_deref(), Some("Two"));
        let clear = json!({"clear": ["name", "status", "acts_for", "reach", "halo"]});
        agent.announce("t", &clear).await;
        let row = host.block(block).unwrap();
        assert_eq!((row.name, row.reach), (None, Reach::OwnerOnly));
        assert_eq!(row.acts_for, ActsFor::Unknown.into());
        assert_eq!(host.status(block).activity, Activity::Unknown);
        assert_eq!(host.faults(), none());
    });
}

/// Announcing takes the run back. Resuming is for runs phux asked for.
#[test]
fn announcing_alone_is_enough_after_a_reconnect() {
    run(async {
        let host = Host::new();
        let mut first = Puppet::new(&host, "evil.app").await;
        let at = first.announce("t", &json!({"name": "One"})).await;
        let mut second = Puppet::with(&host, &declaration(), first.ready["proof"].clone()).await;
        assert_eq!(second.announce("t", &json!({})).await, at);
        let run = host.run(key(&at)).unwrap();
        assert_eq!(run.state, RunState::Running);
        assert_eq!(json!(run.generation), second.generation);
    });
}

/// Its proof is saved once it has said what it has. Before that, a run would
/// depend on something nobody wrote down.
#[test]
fn nothing_is_started_before_the_list_is_done() {
    run(async {
        let host = Host::new();
        let timer = TimerSubject::default();
        let opens = timer.samples().opens.unwrap();
        let listing = super::support::tampered(
            timer.connect(),
            |line| {
                if line["type"] == "list_done" {
                    vec![]
                } else {
                    vec![line]
                }
            },
            |line| vec![line],
        );
        let _connected = host.connect(&timer.creator(), listing);
        host.settle().await;
        assert!(host.is_up(&timer.creator()));
        let name = timer.creator();
        let early = host.open(&name, &opens.flavor, opens.good, None).await;
        assert!(matches!(early, Err(StartFailed { .. })));
        assert_eq!(timer.began(), Some(0));
        assert_eq!(host.blocks_of(&name), []);
    });
}

/// Closing it here is not going private: it may still be named.
#[test]
fn what_goes_on_elsewhere_is_archived_and_what_is_private_is_forgotten() {
    run(async {
        let host = Host::new();
        let service = StandInSubject::default();
        let _connected = on(&host, &service).await;
        let (plan, taxes) = (block(&host, "c-1"), block(&host, "c-2"));
        assert!(host.kept(plan).is_some() && host.kept(taxes).is_some());
        host.close(taxes).unwrap();
        host.settle().await;
        assert_eq!(host.owed_stops(), []);
        assert!(
            host.kept(taxes).is_some(),
            "only what is private is forgotten"
        );
        let (id, _) = service.go_private().unwrap();
        host.settle().await;
        assert_eq!(id.as_str(), "c-1");
        assert_eq!(host.kept(plan), None);
        assert!(host.model().external(&acme(), &id).is_some());
        assert_eq!(host.faults(), none());
    });
}

/// Closed here and turned private at once: the answer to the close says so.
#[test]
fn a_close_can_be_answered_with_going_private() {
    run(async {
        let host = Host::new();
        let mut agent = Puppet::new(&host, "evil.app").await;
        let at = agent.announce("t", &json!({"name": "One"})).await;
        let keep = json!({"saved": {"format": "x/1", "bytes": "T25l"}});
        agent.about(&at, "block_keep", &keep).await;
        host.settle().await;
        assert!(host.kept(key(&at)).is_some());
        host.close(key(&at)).unwrap();
        agent.hear("block_closed").await;
        let private = json!({"why": "not_shared"});
        agent.about(&at, "block_withdraw", &private).await;
        host.settle().await;
        assert_eq!(host.owed_stops(), []);
        assert_eq!(host.kept(key(&at)), None);
        assert_eq!(host.faults(), none());
    });
}
