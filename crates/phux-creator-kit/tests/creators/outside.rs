//! The stand-in's story: a program phux has never heard of, with
//! conversations of its own, several people, and no manners about leaving.

use phux_core::block::{
    ActsFor, BlockKey, Evidence, Home, OutsideKind, Party, Reach, RunId, RunState,
};
use phux_creator_kit::stand_in::StandIn;
use phux_creator_kit::{EchoSubject, Host, Restart, StandInSubject, Subject, Use, owner, tell};
use phux_resource::creator::{
    Activity, AnswerVerdict, Body, CallFailed, FromCreator, Input, InputAct, Reply, RunAt, Stop,
    TELL, ToCore,
};
use serde_json::{Value, json};

use super::support::{acme, block, connected, listed, run, said, tampered};

async fn told(host: &Host, block: BlockKey, words: &str) {
    let used = Use {
        method: TELL.parse().unwrap(),
        args: tell(words),
        from: owner(),
    };
    host.call(block, used, host.operation()).await.unwrap();
    host.settle().await;
}

#[test]
fn it_announces_what_already_exists_with_no_terminal_in_sight() {
    run(async {
        let (host, _service) = connected().await;
        assert_eq!(host.faults(), Vec::<String>::new());
        let blocks = host.blocks_of(&acme());
        assert_eq!(blocks.len(), 2);
        for block in &blocks {
            assert_eq!((block.bound_to, block.runs_in), (None, None));
            assert_eq!(block.session, host.model().intake());
            assert_eq!(block.reach, Reach::OwnerOnly);
            assert_eq!(block.acts_for, ActsFor::Shared.into());
            assert_eq!(block.home, Home::Here);
            assert!(block.detached.is_some() && !block.facts.can_run_again);
        }
        let plan = host.block(block(&host, "c-1")).unwrap();
        assert_eq!(plan.name.as_deref(), Some("Release plan"));
        assert_eq!(
            plan.started_by.evidence,
            Evidence::Vouched { by: acme() }.into()
        );
        let Some(Party::Outside { id, kind, .. }) = plan.started_by.party.known() else {
            panic!("{:?}", plan.started_by);
        };
        assert_eq!(
            (id.as_str(), kind.known()),
            ("alice", Some(&OutsideKind::Person))
        );
        // A field it has and this phux does not.
        assert_eq!(host.notes(), ["flavors.0.mood: not known to this phux"]);
    });
}

/// Records come from several people, and one of them is kept back.
#[test]
fn every_record_says_who_wrote_it_and_what_was_withheld() {
    run(async {
        let (host, _service) = connected().await;
        let plan = block(&host, "c-1");
        told(&host, plan, "psst, the budget is gone").await;
        let said = said(&host, plan);
        let by: Vec<_> = said.iter().map(|(by, _)| by.as_str()).collect();
        assert_eq!(by, ["bob", "alice", "alice", "helper"]);
        let log = host.log(plan, "events");
        assert!(log[2].withheld && log[2].body.is_empty());
        assert!(!log[3].withheld);
        assert!(log.iter().all(|record| {
            record.by.as_ref().unwrap().evidence == Evidence::Vouched { by: acme() }.into()
        }));
    });
}

/// phux lets each of these through. Whose conversation it is, only Acme
/// knows.
#[test]
fn each_person_reaches_only_their_own_conversations() {
    run(async {
        let (host, _service) = connected().await;
        let (plan, taxes) = (block(&host, "c-1"), block(&host, "c-2"));
        let read = |method: &str, from| Use {
            method: method.parse().unwrap(),
            args: tell(""),
            from,
        };
        let bob = || StandInSubject::person("bob");
        let members = host.read(plan, read("members", bob())).await.unwrap();
        assert_eq!(members.bytes, "alice\nbob");
        let refused = host.read(taxes, read("members", bob())).await.unwrap_err();
        assert!(matches!(refused, CallFailed::Refused { .. }), "{refused}");
        let name = acme();
        let list = |from| host.ask_of(&name, read("conversations", from), None);
        assert_eq!(list(bob()).await.unwrap().bytes, "Release plan");
        assert_eq!(
            list(owner()).await.unwrap().bytes,
            "Release plan\nAlice's taxes"
        );
        // The same words with weaker evidence are nobody.
        let mut claimed = owner();
        claimed.evidence = Evidence::SameSession.into();
        list(claimed).await.unwrap_err();
        assert_eq!(host.log(taxes, "events"), []);
    });
}

/// A structured question from something with no terminal, for a person only.
#[test]
fn only_a_person_answers_and_only_once() {
    run(async {
        let (host, _service) = connected().await;
        let plan = block(&host, "c-1");
        told(&host, plan, "ask: Friday or Monday?").await;
        assert_eq!(host.status(plan).activity, Activity::NeedsYou);
        let ask = host.asks(plan).remove(0);
        let choose = |id: &str| Reply::Choice {
            chosen: [id.to_owned()].into(),
            custom: None,
        };
        // An agent on this host, and Bob on Acme's word: neither is evidence.
        let mut agent = owner();
        agent.party = Party::Block(phux_core::block::BlockRef {
            host: host.model().host(),
            block: block(&host, "c-2"),
        })
        .into();
        for by in [agent, StandInSubject::person("bob")] {
            let answer = host.reply_to(&ask, choose("friday"), by);
            let verdict = host.answer(plan, answer).await;
            assert!(
                matches!(verdict, AnswerVerdict::Refused { .. }),
                "{verdict:?}"
            );
        }
        assert_eq!(host.asks(plan).len(), 1);
        let wrong = host.reply_to(&ask, choose("sunday"), owner());
        let verdict = host.answer(plan, wrong).await;
        assert!(
            matches!(verdict, AnswerVerdict::Refused { .. }),
            "{verdict:?}"
        );
        let answer = host.reply_to(&ask, choose("monday"), owner());
        assert_eq!(host.answer(plan, answer).await, AnswerVerdict::Taken);
        host.settle().await;
        assert_eq!(host.asks(plan), []);
        assert_eq!(host.status(plan).activity, Activity::Idle);
        let last = said(&host, plan).pop().unwrap();
        assert_eq!(last, ("alice".into(), "I choose monday.".into()));
    });
}

/// The lane's own proof. phux restarts, a newer build has written fields this
/// one does not know, a person has moved and renamed things, and the creator
/// is gone and comes back: it is the same two blocks, nothing is said twice,
/// and nothing it did not name has changed.
#[test]
fn outside_creator_blocks_survive_disconnect_and_keep_unknown_fields() {
    run(async {
        let host = Host::new();
        let service = StandInSubject::default();
        let first = host.connect(&acme(), service.connect());
        listed(&host).await;
        let (plan, taxes) = (block(&host, "c-1"), block(&host, "c-2"));
        told(&host, plan, "ask: Friday or Monday?").await;
        host.place(plan).unwrap();
        host.rename(taxes, "Do not open").unwrap();
        let place = host.model().place(plan);
        let log = host.log(plan, "events");
        let generation = host.generation(&acme());

        // Gone, without a word.
        host.cut(&first);
        assert!(!host.is_up(&acme()));
        assert_eq!(host.run(plan).unwrap().state, RunState::Running);
        assert_eq!(host.model().place(plan), place);
        let used = Use {
            method: TELL.parse().unwrap(),
            args: tell("anyone?"),
            from: owner(),
        };
        let away = host.call(plan, used, host.operation()).await.unwrap_err();
        assert!(matches!(away, CallFailed::Refused { .. }), "{away}");

        host.restart(Restart::Upgrade, |stored| {
            for (n, row) in stored.blocks.iter_mut().enumerate() {
                *row = with(row, &["later"], json!({"n": n, "half": 0.1}));
                *row = with(row, &["facts", "glows"], json!(true));
                *row = with(row, &["run", "lap"], json!(7));
                *row = with(row, &["started_by", "mood"], json!("good"));
            }
            for row in stored.externals.iter_mut().chain(&mut stored.tabs) {
                *row = with(row, &["later"], json!([1, {"deep": null}]));
            }
        })
        .unwrap();
        let before = host.stored().unwrap();

        let _second = host.connect(&acme(), service.connect());
        listed(&host).await;
        assert_eq!(host.faults(), Vec::<String>::new());
        assert!(host.generation(&acme()) > generation);
        assert_eq!((block(&host, "c-1"), block(&host, "c-2")), (plan, taxes));
        assert_eq!(host.blocks_of(&acme()).len(), 2);
        assert_eq!(host.model().place(plan), place, "nobody asked it to move");
        let named = host.block(taxes).unwrap().name;
        assert_eq!(named.as_deref(), Some("Do not open"));
        assert_eq!(host.log(plan, "events"), log, "nothing was said twice");
        assert_eq!(host.asks(plan).len(), 1, "it still asks");

        // Only what announcing may change did: who holds the run. The name
        // a person gave it stays.
        let after = host.stored().unwrap();
        assert_eq!(after.tabs, before.tabs);
        assert_eq!(after.externals, before.externals);
        assert_eq!(after.sessions, before.sessions);
        for (before, after) in before.blocks.iter().zip(&after.blocks) {
            let changed = differences(&json_of(before), &json_of(after));
            let allowed = ["revision", "run.generation"];
            assert!(
                changed.iter().all(|at| allowed.contains(&at.as_str())),
                "{changed:?}"
            );
            assert!(changed.contains(&"run.generation".to_owned()));
        }

        // And it goes on from there.
        told(&host, plan, "Still here.").await;
        assert_eq!(host.log(plan, "events").len(), log.len() + 2);
        assert_eq!(host.faults(), Vec::<String>::new());
    });
}

fn json_of(row: &str) -> Value {
    serde_json::from_str(row).unwrap()
}

fn with(row: &str, path: &[&str], value: Value) -> String {
    let mut json = json_of(row);
    let slot = path.iter().fold(&mut json, |at, name| &mut at[*name]);
    assert!(slot.is_null(), "{path:?} is known");
    *slot = value;
    json.to_string()
}

/// The paths whose values differ.
fn differences(a: &Value, b: &Value) -> Vec<String> {
    match (a, b) {
        (Value::Object(a), Value::Object(b)) => {
            let names: std::collections::BTreeSet<_> = a.keys().chain(b.keys()).collect();
            let of = |name: &String| {
                let (a, b) = (a.get(name), b.get(name));
                let null = Value::Null;
                let inner = differences(a.unwrap_or(&null), b.unwrap_or(&null));
                let paths = inner.into_iter().map(|at| match at.as_str() {
                    "" => name.clone(),
                    at => format!("{name}.{at}"),
                });
                paths.collect::<Vec<_>>()
            };
            names.into_iter().flat_map(of).collect()
        }
        (a, b) if a == b => Vec::new(),
        _ => vec![String::new()],
    }
}

/// Whoever waits when it disappears learns that nobody knows, and phux never
/// asks again by itself.
#[test]
fn an_answer_on_its_way_when_it_disappears_is_unknown_and_not_sent_again() {
    run(async {
        let host = Host::new();
        let service = StandInSubject::default();
        // The service hears the answer. What it says to it is lost.
        let deaf = tampered(
            service.connect(),
            |line| {
                if line["type"] == "answer_taken" {
                    vec![]
                } else {
                    vec![line]
                }
            },
            |line| vec![line],
        );
        let first = host.connect(&acme(), deaf);
        listed(&host).await;
        let plan = block(&host, "c-1");
        told(&host, plan, "ask: Friday or Monday?").await;
        let ask = host.asks(plan).remove(0);
        let reply = Reply::Choice {
            chosen: ["friday".to_owned()].into(),
            custom: None,
        };
        let answer = host.reply_to(&ask, reply, owner());
        let waiting = {
            let (host, answer) = (host.clone(), answer.clone());
            tokio::task::spawn_local(async move { host.answer(plan, answer).await })
        };
        host.settle().await;
        assert!(!waiting.is_finished());
        host.cut(&first);
        assert_eq!(waiting.await.unwrap(), AnswerVerdict::Unknown);
        let _second = host.connect(&acme(), service.connect());
        listed(&host).await;
        let chosen = said(&host, plan)
            .iter()
            .filter(|(_, text)| text.contains("choose"))
            .count();
        assert!(chosen <= 1);
        // The person asks what became of it, under the same name: once.
        let verdict = host.answer_late(plan, answer).await;
        assert_eq!(verdict, AnswerVerdict::Taken);
        host.settle().await;
        let chosen = said(&host, plan)
            .iter()
            .filter(|(_, text)| text.contains("choose"))
            .count();
        assert_eq!(chosen, 1);
    });
}

/// Closing is a person's word, and only a person takes it back.
#[test]
fn what_was_closed_here_comes_back_only_when_a_person_asks() {
    run(async {
        let (host, service) = connected().await;
        let (plan, run) = (block(&host, "c-1"), RunId::FIRST);
        host.close(plan).unwrap();
        host.settle().await;
        let again = |by: Option<Value>| {
            json!({
                "type": "block_announce",
                "generation": host.generation(&acme()),
                "announce": {"external": "c-1", "flavor": "conversation", "again": by},
            })
        };
        let program = json!({"party": {"outside": {
            "creator": "acme.campfire", "id": "bot", "kind": "program",
        }}});
        let alice = json!({"party": {"outside": {
            "creator": "acme.campfire", "id": "alice", "kind": "person",
        }}});
        for by in [None, Some(program)] {
            service.say(&again(by).to_string());
            host.settle().await;
            assert_eq!(host.block(plan), None);
        }
        service.say(&again(Some(alice)).to_string());
        host.settle().await;
        let back = host.block(plan).unwrap();
        assert_eq!(
            back.run.unwrap().id,
            run.next(),
            "a run number is never used twice"
        );
        assert_eq!(host.faults(), Vec::<String>::new());
    });
}

/// Another program under the same name, such as a second editor window.
#[test]
fn a_second_adapter_does_not_take_what_a_live_one_holds() {
    run(async {
        let (host, service) = connected().await;
        let held = host.run(block(&host, "c-1")).unwrap().generation;
        let other = StandInSubject::default();
        let second = host.connect(&acme(), other.connect());
        host.settle().await;
        assert!(host.generation(&acme()) > Some(held));
        assert_eq!(host.run(block(&host, "c-1")).unwrap().generation, held);
        assert_eq!(host.blocks_of(&acme()).len(), 2);
        assert_eq!(host.faults(), Vec::<String>::new());
        // The first one goes on.
        assert!(service.stir());
        host.settle().await;
        assert_eq!(host.log(block(&host, "c-2"), "events").len(), 1);
        host.cut(&second);
        assert_eq!(host.faults(), Vec::<String>::new());
    });
}

/// What it leaves out of its list is lost: not finished, and not failed.
#[test]
fn a_run_it_does_not_take_back_is_lost_and_can_still_return() {
    run(async {
        let host = Host::new();
        let service = StandInSubject::default();
        let first = host.connect(&acme(), service.connect());
        listed(&host).await;
        let plan = block(&host, "c-1");
        let run = host.run(plan).unwrap();
        host.cut(&first);
        // It came back empty-handed.
        let (ours, theirs) = phux_creator_kit::link();
        let second = host.connect(&acme(), theirs);
        let register = service.with(StandIn::connect).remove(0);
        ours.send.send(register).await.unwrap();
        host.until("it registered", |host| host.generation(&acme()))
            .await
            .unwrap();
        let generation = host.generation(&acme()).unwrap();
        let done = ToCore::Said(FromCreator::ListDone { generation });
        assert_eq!(host.run(plan).unwrap().state, RunState::Running);
        ours.send.send(done.to_line().unwrap()).await.unwrap();
        listed(&host).await;
        let lost = host.run(plan).unwrap();
        assert_eq!(
            (lost.state, lost.ended, lost.outcome),
            (RunState::Lost, None, None)
        );
        // It remembers after all.
        let at = RunAt {
            block: plan,
            run: run.id,
            generation,
        };
        let resumed = ToCore::Said(FromCreator::RunResumed { at, proc: None });
        ours.send.send(resumed.to_line().unwrap()).await.unwrap();
        host.settle().await;
        assert_eq!(host.run(plan).unwrap().state, RunState::Running);
        assert_eq!(host.faults(), Vec::<String>::new());
        host.cut(&second);
    });
}

/// A linked creator that is typed into keeps what it must without being
/// asked, because one that is gone can't be asked.
#[test]
fn what_a_creator_keeps_is_there_after_its_run_is_over() {
    run(async {
        let host = Host::new();
        let echo = EchoSubject::default();
        let _connected = host.connect(&echo.creator(), echo.connect());
        host.settle().await;
        let opens = echo.samples().opens.unwrap();
        let name = echo.creator();
        let opened = host.open(&name, &opens.flavor, opens.good, None).await;
        let (block, run) = opened.unwrap();
        assert_eq!(host.kept(block), None);
        let input = Input {
            format: "text/plain".parse().unwrap(),
            body: Body::from("bye\n"),
            act: InputAct::Typed,
            operation: Some(host.operation()),
            quiet_ms: None,
            for_reader: None,
        };
        host.input(block, input).await.unwrap();
        host.stop(block, Stop::Now);
        host.until("it ended", |host| host.ended(block, run))
            .await
            .unwrap();
        assert_eq!(host.kept(block).unwrap().bytes, "hello bye\n");
        assert_eq!(host.faults(), Vec::<String>::new());
    });
}

/// It can't be anyone but who it was installed as.
#[test]
fn a_creator_is_who_it_was_installed_as() {
    run(async {
        let host = Host::new();
        let service = StandInSubject::default();
        let name = "phux.terminal".parse().unwrap();
        let _connected = host.connect(&name, service.connect());
        host.settle().await;
        assert!(!host.is_up(&name));
        assert_eq!(
            host.faults(),
            ["refused: installed as phux.terminal, not acme.campfire"]
        );
    });
}
