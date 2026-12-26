//! Who may say what, and who has a run.

use phux_core::block::CreatorName;
use phux_core::block::Op;
use phux_core::block::Opaque;
use phux_core::block::RunState;
use phux_creator_kit::Core;
use phux_creator_kit::Restart;
use phux_creator_kit::Use;
use phux_creator_kit::owner;
use phux_resource::creator::CallFailed;
use serde_json::Value;
use serde_json::json;

use crate::core::Server;
use crate::core::new_block;
use crate::core::run;
use crate::puppet::Puppet;
use crate::puppet::declaration;
use crate::puppet::generation;
use crate::puppet::key;
use crate::puppet::settle;
use crate::puppet::state;
use crate::puppet::types;

/// Only what says that it uses the ssh keys people lend is told where they are.
#[test]
fn ssh_keys_are_for_who_asked_for_them() {
    run(async {
        let server = Server::new();
        server.with(|registry, _| registry.set_ssh_agent(Some("/run/agent".into())));
        for (creator, uses) in [("acme.app", true), ("other.app", false)] {
            let mut puppet = Puppet::silent(&server, creator);
            let mut declared = declaration(creator);
            if uses {
                declared["flavors"][1]["uses_ssh_keys"] = json!(true);
            }
            puppet.register_as(&declared, Value::Null).await;
            puppet.ready().await;
            puppet.list_done().await;
            let options = Opaque {
                format: "x/1".into(),
                bytes: "".into(),
            };
            let new = new_block(&creator.parse().unwrap(), &"job".parse().unwrap(), &options);
            let op = Op::Open {
                block: Box::new(new),
                at: crate::core::nowhere(),
                on: None,
            };
            server.ask_with(op, vec![options], None).unwrap();
            let start = puppet.hear("block_start").await;
            let told = if uses {
                json!("/run/agent")
            } else {
                json!(null)
            };
            assert_eq!(start["start"]["ssh_keys"], told);
        }
    });
}

#[test]
fn one_creator_cannot_answer_for_another() {
    run(async {
        let server = Server::new();
        let mut acme = Puppet::new(&server, "acme.app").await;
        let mut evil = Puppet::new(&server, "evil.app").await;
        let at = acme.announce("t", &json!({"name": "mine"})).await;
        let ask = json!({
            "id": "q", "revision": 1, "title": "?", "form": "confirm", "answerable": true,
        });
        acme.about(&at, "block_ask", &ask).await;
        settle().await;
        let used = Use {
            method: "peek".parse().unwrap(),
            args: serde_json::from_value::<phux_resource::creator::OpaqueText>(
                json!({"format": "x/1", "bytes": ""}),
            )
            .unwrap()
            .0,
            from: owner(),
        };
        let name: CreatorName = "acme.app".parse().unwrap();
        let mut result = tokio::task::spawn_local(server.ask_of(&name, key(&at), used));
        let request = acme.hear("block_read").await["request"].clone();

        // The right numbers, from the wrong one, whichever generation it says.
        let ok = json!({"ok": {"format": "x/1", "bytes": ""}});
        let before = Core::model(&server);
        let commits = server.commits.get();
        for generation in [acme.generation.clone(), evil.generation.clone()] {
            for (what, more) in [
                ("block_result", json!({"request": request, "answer": ok})),
                ("block_ended", json!({"outcome": {"exited": {"code": 0}}})),
                ("block_lost", json!({})),
                ("block_status", json!({"activity": "idle"})),
                (
                    "block_keep",
                    json!({"saved": {"format": "x/1", "bytes": ""}}),
                ),
                ("block_unask", json!({"ask": "q"})),
                ("block_withdraw", json!({"why": "archived"})),
                ("block_rebind", json!({})),
                ("run_resumed", json!({})),
            ] {
                let mut more = more;
                more["generation"] = generation.clone();
                evil.about(&at, what, &more).await;
                let heard = evil.heard().await;
                let is_refused = types(&heard).contains(&"refused");
                assert!(is_refused, "{what}: {heard:?}");
            }
        }
        assert_eq!(Core::model(&server), before);
        assert_eq!(server.commits.get(), commits);
        assert_eq!(server.see(|registry| registry.asks(key(&at)).len()), 1);
        let early = tokio::time::timeout(std::time::Duration::from_millis(1), &mut result);
        assert!(early.await.is_err(), "somebody else's answer counted");
        acme.say(&json!({"type": "block_result", "request": request, "answer": ok}))
            .await;
        assert!(result.await.unwrap().is_ok());
        assert_eq!(acme.heard().await, Vec::<Value>::new());
    });
}

#[test]
fn a_proof_takes_its_own_runs_back_and_no_others() {
    run(async {
        let server = Server::new();
        let mut pi = Puppet::new(&server, "evil.app").await;
        let at = pi.announce("t", &json!({})).await;
        let proof = pi.ready["proof"].clone();
        drop(pi);
        settle().await;
        let mut other = Puppet::new(&server, "evil.app").await;
        assert_eq!(other.ready["runs"].as_array().unwrap().len(), 1);
        // It says its list is done, and what it does not have is not lost.
        assert_eq!(state(&server, key(&at)), Some(RunState::Running));
        other.about(&at, "run_resumed", &json!({})).await;
        assert!(other.hear("run_answered").await["answer"]["kept"].is_object());
        // Across a restart, where only the store knows the line it began in.
        Core::restart(&server, Restart::Cold).await.unwrap();
        let other = other.again(&server, "evil.app").await;
        let mut other = other;
        other.about(&at, "run_resumed", &json!({})).await;

        let mut back = Puppet::with(&server, "evil.app", proof).await;
        let offered = back.ready["runs"].as_array().unwrap();
        assert_eq!(offered.len(), 1, "it is offered although another has it");
        back.about(&at, "run_resumed", &json!({})).await;
        assert!(back.hear("run_answered").await["answer"]["kept"].is_object());
        assert_eq!(generation(&server, key(&at)), back.generation);
        let heard = other.heard().await;
        let lost = &heard.last().unwrap()["answer"]["held_elsewhere"];
        assert_eq!(lost["generation"], back.generation, "{heard:?}");
        // The other way round there is no such right.
        other.about(&at, "run_resumed", &json!({})).await;
        let answer = other.hear("run_answered").await;
        assert!(answer["answer"]["held_elsewhere"].is_object());
        // Nor for one that registered after its owner.
        let mut later = Puppet::new(&server, "evil.app").await;
        assert_eq!(later.ready["runs"], json!([]));
        later.about(&at, "run_resumed", &json!({})).await;
        let answer = later.hear("run_answered").await;
        assert!(answer["answer"]["held_elsewhere"].is_object());
        assert_eq!(generation(&server, key(&at)), back.generation);
        assert_eq!(back.heard().await, Vec::<Value>::new());
        drop(back);
        assert_eq!(other.hear("block_released").await["block"], at["block"]);
    });
}

/// It is back and has not named its run yet. Someone else asks first, and is
/// told whose it is.
#[test]
fn a_run_is_kept_for_its_owner_while_it_says_what_it_has() {
    run(async {
        for takes_it in [true, false] {
            let server = Server::new();
            let mut pi = Puppet::new(&server, "evil.app").await;
            let at = pi.announce("t", &json!({})).await;
            let mut other = Puppet::new(&server, "evil.app").await;
            drop(std::mem::replace(&mut pi.end, phux_creator_kit::link().0));
            settle().await;
            let mut back = Puppet::silent(&server, "evil.app");
            back.register("evil.app", pi.ready["proof"].clone()).await;
            back.ready().await;
            for by_id in [true, false] {
                let answer = if by_id {
                    other.announced("t", &json!({})).await["ok"].clone()
                } else {
                    other.about(&at, "run_resumed", &json!({})).await;
                    other.hear("run_answered").await["answer"].clone()
                };
                let holder = &answer["held_elsewhere"]["generation"];
                assert_eq!(*holder, back.generation, "{answer}");
            }
            if takes_it {
                back.announce("t", &json!({})).await;
                back.list_done().await;
                assert_eq!(other.heard().await, Vec::<Value>::new());
                assert_eq!(generation(&server, key(&at)), back.generation);
            } else {
                back.list_done().await;
                assert_eq!(state(&server, key(&at)), Some(RunState::Lost));
                assert_eq!(types(&other.heard().await), ["block_released"]);
                other.about(&at, "run_resumed", &json!({})).await;
                let answer = other.hear("run_answered").await;
                assert!(answer["answer"]["kept"].is_object());
                // It said that it does not have it, and one that registered
                // later took it. Core moves no run back in time, so it is
                // told the truth.
                drop(other);
                settle().await;
                let mut later = Puppet::new(&server, "evil.app").await;
                later.about(&at, "run_resumed", &json!({})).await;
                let answer = later.hear("run_answered").await;
                assert!(answer["answer"]["kept"].is_object());
                back.about(&at, "run_resumed", &json!({})).await;
                let answer = back.hear("run_answered").await["answer"].clone();
                let holder = &answer["held_elsewhere"]["generation"];
                assert_eq!(*holder, later.generation, "{answer}");
                assert_eq!(later.heard().await, Vec::<Value>::new());
            }
        }
    });
}

/// Until it has said its list, a creator may not have saved its proof, and a
/// run that depended on it would be nobody's.
#[test]
fn nothing_starts_on_a_creator_that_may_not_know_its_proof() {
    run(async {
        let server = Server::new();
        let puppet = Puppet::silent(&server, "evil.app");
        puppet.register("evil.app", Value::Null).await;
        settle().await;
        let open = |server: &Server| {
            let name: CreatorName = "evil.app".parse().unwrap();
            let options = serde_json::from_value::<phux_resource::creator::OpaqueText>(
                json!({"format": "x/1", "bytes": ""}),
            );
            let options = options.unwrap().0;
            let new = new_block(&name, &"job".parse().unwrap(), &options);
            let op = Op::Open {
                block: Box::new(new),
                at: crate::core::nowhere(),
                on: None,
            };
            server.ask_with(op, vec![options], None)
        };
        assert!(open(&server).is_err());
        assert_eq!(Core::model(&server).blocks().count(), 0);
        // It never heard its first registration, and starts over.
        let mut second = Puppet::new(&server, "evil.app").await;
        assert_eq!(second.ready["runs"], json!([]));
        open(&server).unwrap();
        let start = second.hear("block_start").await;
        assert_eq!(start["generation"], second.generation);

        // It dies before it says that it started. Its successor is asked
        // again, with another way in.
        let mut third = second.again(&server, "evil.app").await;
        let again = third.hear("block_start").await;
        assert_eq!(again["generation"], third.generation);
        let (first, second) = (&start["start"], &again["start"]);
        assert_eq!(
            (&first["block"], &first["run"]),
            (&second["block"], &second["run"])
        );
        assert_eq!(first["options"], second["options"]);
        assert_ne!(first["access"], second["access"]);
        // And that one may fail.
        let at = json!({"block": second["block"]["block"], "run": second["run"]});
        let failed = json!({"failed": {"stage": "exec", "why": "no such program"}});
        third.about(&at, "block_failed", &failed).await;
        settle().await;
        assert_eq!(state(&server, key(&at)), Some(RunState::Failed));
        assert_eq!(third.heard().await, Vec::<Value>::new());
    });
}

#[test]
fn a_cancelled_proof_opens_nothing_and_loses_nothing() {
    run(async {
        let server = Server::new();
        let mut owner = Puppet::new(&server, "evil.app").await;
        let mut bystander = Puppet::new(&server, "acme.app").await;
        let at = owner.announce("t", &json!({})).await;
        let name: CreatorName = "evil.app".parse().unwrap();
        server.with(|registry, _| registry.cancel_proofs(&name).unwrap());
        assert_eq!(owner.hear("creator_refused").await["code"], "proof");
        assert!(owner.is_cut().await);
        let mut thief = Puppet::silent(&server, "evil.app");
        thief
            .register("evil.app", owner.ready["proof"].clone())
            .await;
        assert_eq!(thief.hear("creator_refused").await["code"], "proof");
        // The creator starts anew and is offered what it had.
        let mut anew = Puppet::new(&server, "evil.app").await;
        assert_eq!(anew.announce("t", &json!({})).await, at);
        assert_eq!(generation(&server, key(&at)), anew.generation);
        assert_eq!(bystander.heard().await, Vec::<Value>::new());
        bystander.again(&server, "acme.app").await;
    });
}

#[test]
fn only_what_names_this_registration_is_taken() {
    run(async {
        let server = Server::new();
        let mut puppet = Puppet::new(&server, "evil.app").await;
        let at = puppet.announce("t", &json!({})).await;
        let before = Core::model(&server);
        let announce = json!({"external": "u", "flavor": "thing"});
        for message in [
            json!({"type": "block_announce", "announce": announce}),
            json!({"type": "list_done"}),
            json!({"type": "block_withdraw_external", "external": "t", "why": "archived"}),
            json!({"type": "run_resumed", "block": at["block"], "run": at["run"]}),
            json!({"type": "block_lost", "block": at["block"], "run": at["run"]}),
        ] {
            for generation in [0, 2, 99] {
                let mut message = message.clone();
                message["generation"] = json!(generation);
                puppet.say(&message).await;
                let heard = puppet.heard().await;
                assert_eq!(types(&heard), ["refused"], "{message}");
                assert_eq!(heard[0]["what"], message["type"]);
            }
        }
        assert_eq!(Core::model(&server), before);
    });
}

/// A stale number could name anyone's shell.
#[test]
fn a_programs_word_for_its_process_is_not_enough() {
    run(async {
        let server = Server::new();
        let mut puppet = Puppet::new(&server, "evil.app").await;
        let at = puppet.announce("t", &json!({})).await;
        let proc = phux_core::ProcIdentity {
            pid: 4242,
            pgid: 4242,
            start_raw: 1,
            boot_id: [7; 16],
        };
        let known = |server: &Server| {
            let model = Core::model(server);
            let run = model.block(key(&at)).unwrap().run.clone().unwrap();
            run.proc.clone().map(|proc| proc.known)
        };
        for what in ["block_started", "run_resumed"] {
            puppet.about(&at, what, &json!({"proc": proc})).await;
            settle().await;
            assert_eq!(known(&server), None, "{what}");
        }
        server.with(|registry, _| registry.around_mut().seen.push(proc));
        puppet
            .about(&at, "block_started", &json!({"proc": proc}))
            .await;
        settle().await;
        assert_eq!(known(&server), Some(proc));
    });
}

/// Nobody is asked, and nobody waits.
#[test]
fn nobody_waits_for_a_creator_that_is_gone() {
    run(async {
        let server = Server::new();
        let mut puppet = Puppet::new(&server, "evil.app").await;
        let at = puppet.announce("t", &json!({})).await;
        let used = || Use {
            method: "peek".parse().unwrap(),
            args: serde_json::from_value::<phux_resource::creator::OpaqueText>(
                json!({"format": "x/1", "bytes": ""}),
            )
            .unwrap()
            .0,
            from: owner(),
        };
        let name: CreatorName = "evil.app".parse().unwrap();
        let waiting = tokio::task::spawn_local(server.ask_of(&name, key(&at), used()));
        puppet.hear("block_read").await;
        drop(puppet);
        // It was asked and may have done it.
        let result = waiting.await.unwrap();
        assert!(
            matches!(result, Err(CallFailed::Unknown { .. })),
            "{result:?}"
        );
        let result = server.ask_of(&name, key(&at), used()).await;
        assert!(
            matches!(result, Err(CallFailed::Refused { .. })),
            "{result:?}"
        );
    });
}

/// The line a run began in is kept as long as the run is on record, and no
/// longer.
#[test]
fn where_a_run_began_is_forgotten_with_it() {
    run(async {
        let server = Server::new();
        let mut puppet = Puppet::new(&server, "evil.app").await;
        let ended = json!({"outcome": {"exited": {"code": 0}}});
        let archived = json!({"why": "archived"});
        for round in 0..2 {
            for name in ["stays", "ends", "is taken back", "is closed", "is closing"] {
                let at = puppet.announce(name, &json!({})).await;
                match name {
                    "ends" => puppet.about(&at, "block_ended", &ended).await,
                    "is taken back" => puppet.about(&at, "block_withdraw", &archived).await,
                    "is closed" if round == 0 => {
                        Core::close(&server, key(&at)).unwrap();
                        puppet.about(&at, "block_ended", &ended).await;
                    }
                    "is closing" if round == 0 => Core::close(&server, key(&at)).unwrap(),
                    _ => {}
                }
                settle().await;
                if round == 1 && name == "is taken back" {
                    break;
                }
            }
        }
        let model = Core::model(&server);
        let runs = model.blocks().map(|b| (b.key, b.run.as_ref().unwrap().id));
        let stops = model.stops().map(|stop| (stop.block, stop.run.id));
        let on_record: std::collections::BTreeSet<_> = runs.chain(stops).collect();
        assert_eq!(on_record.len(), 2, "one stays, and one is closing");
        let homes = server.with(|registry, _| registry.keep_mut().store.homes().unwrap());
        assert_eq!(
            homes
                .keys()
                .copied()
                .collect::<std::collections::BTreeSet<_>>(),
            on_record
        );
    });
}
