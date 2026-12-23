//! How much one creator may say, and what happens to one that says more.

use phux_core::block::RunState;
use phux_creator_kit::Core;
use phux_creator_kit::Restart;
use phux_server::creators::BAD_LINES;
use phux_server::creators::BURST;
use phux_server::creators::MAX_IDS;
use phux_server::creators::MAX_SAVED_TOTAL;
use serde_json::Value;
use serde_json::json;

use crate::core::Server;
use crate::core::run;
use crate::puppet::Puppet;
use crate::puppet::key;
use crate::puppet::settle;
use crate::puppet::state;
use crate::puppet::types;

#[test]
fn a_creator_that_stops_reading_slows_nobody() {
    run(async {
        let server = Server::new();
        let mut deaf = Puppet::new(&server, "deaf.app").await;
        let mut other = Puppet::new(&server, "acme.app").await;
        let at = deaf.announce("t", &json!({})).await;
        let fine = other.announce("t", &json!({})).await;
        let block = key(&at);
        let size = phux_resource::creator::Size {
            width: 80,
            height: 24,
            unit: phux_resource::creator::SizeUnit::Cells,
            cell: None,
        };
        let mut sent = 0;
        while server.see(|registry| registry.is_connected(deaf.id)) {
            Core::resize(&server, block, size);
            Core::resize(&server, key(&fine), size);
            sent += 1;
            assert!(sent < 2_000, "it is never given up");
            tokio::task::yield_now().await;
            // The other one reads.
            while other.end.recv.try_recv().is_ok() {}
        }
        assert!(server.see(|registry| registry.is_connected(other.id)));
        // Its block stays as it was, and a call says that nobody is there.
        assert_eq!(state(&server, block), Some(RunState::Running));
        assert_eq!(
            state(&server, key(&fine)),
            Some(RunState::Running),
            "{sent} sent"
        );
        // It can come back.
        let back = deaf.again(&server, "deaf.app").await;
        assert_eq!(back.ready["runs"].as_array().unwrap().len(), 1);
    });
}

#[test]
fn a_program_that_talks_nonsense_is_refused_and_then_cut() {
    run(async {
        let server = Server::new();
        let mut puppet = Puppet::new(&server, "evil.app").await;
        for n in 1..BAD_LINES {
            let line = if n % 2 == 0 {
                "{"
            } else {
                r#"{"type":"list_done","generation":1,"token":"x"}"#
            };
            puppet.end.send.send(line.to_owned()).await.unwrap();
        }
        let heard = puppet.heard().await;
        assert_eq!(heard.len(), BAD_LINES as usize - 1);
        assert!(heard.iter().all(|said| said["type"] == "refused"));
        puppet.announce("t", &json!({})).await;
        puppet.end.send.send("]".to_owned()).await.unwrap();
        assert_eq!(puppet.hear("creator_refused").await["code"], "other");
        assert!(puppet.is_cut().await);
    });
}

#[test]
fn what_is_not_paid_for_ends_the_connection_unread() {
    run(async {
        let server = Server::new();
        let mut puppet = Puppet::new(&server, "evil.app").await;
        let at = puppet.announce("t", &json!({})).await;
        let credit = puppet.ready["limits"]["credit"].as_u64().unwrap();
        // While nothing can be stored nothing is given back.
        server.works.set(Some(0));
        let bytes = "A".repeat(1_000_000);
        let keep = json!({"saved": {"format": "x/1", "bytes": bytes}});
        let mut sent = 0;
        while sent + 1_100_000 < credit {
            puppet.about(&at, "block_keep", &keep).await;
            sent += 1_000_000;
        }
        assert_eq!(puppet.heard().await, Vec::<Value>::new());
        assert!(server.see(|registry| registry.is_connected(puppet.id)));
        for _ in 0..2 {
            if puppet.end.send.is_closed() {
                break;
            }
            puppet.about(&at, "block_keep", &keep).await;
            settle().await;
        }
        assert_eq!(puppet.hear("creator_refused").await["code"], "credit");
        server.works.set(None);
        assert_eq!(state(&server, key(&at)), Some(RunState::Running));
    });
}

#[test]
fn what_all_its_blocks_save_has_a_limit() {
    run(async {
        let server = Server::new();
        let mut puppet = Puppet::new(&server, "evil.app").await;
        let mut other = Puppet::new(&server, "acme.app").await;
        // A megabyte each, as base64.
        let bytes = "AAAA".repeat(1024 * 1024 / 3);
        let keep = json!({"saved": {"format": "x/1", "bytes": bytes}});
        let blocks = MAX_SAVED_TOTAL / (1024 * 1024);
        let mut first = None;
        for n in 0..blocks {
            let at = puppet.announce(&format!("t{n}"), &json!({})).await;
            puppet.about(&at, "block_keep", &keep).await;
            let heard = puppet.heard().await;
            assert!(!types(&heard).contains(&"refused"), "{n}");
            first.get_or_insert(at);
        }
        let one_more = puppet.announce("more", &json!({})).await;
        puppet.about(&one_more, "block_keep", &keep).await;
        let refused = puppet.hear("refused").await;
        assert_eq!(refused["what"], "block_keep");
        assert_eq!(refused["block"], one_more["block"]);
        // In place of what it has it still can, and so can everyone else.
        puppet
            .about(&first.clone().unwrap(), "block_keep", &keep)
            .await;
        let theirs = other.announce("t", &json!({})).await;
        other.about(&theirs, "block_keep", &keep).await;
        assert!(!types(&puppet.heard().await).contains(&"refused"));
        assert_eq!(other.heard().await, Vec::<Value>::new());
        // It counts what is there and not what was.
        Core::restart(&server, Restart::Cold).await.unwrap();
        let mut puppet = puppet.again(&server, "evil.app").await;
        let at = puppet.announce("more", &json!({})).await;
        puppet.about(&at, "block_keep", &keep).await;
        assert_eq!(puppet.hear("refused").await["what"], "block_keep");
        let gone = json!({
            "type": "block_withdraw_external", "external": "t0", "why": "archived",
        });
        puppet.say(&gone).await;
        puppet.about(&at, "block_keep", &keep).await;
        assert!(!types(&puppet.heard().await).contains(&"refused"));
    });
}

/// An author plans with the number in the guide, and with what it says about
/// using an id again.
#[test]
fn the_guide_is_right_about_ids() {
    let root = std::env::var_os("CARGO_MANIFEST_DIR").unwrap();
    let page = std::path::Path::new(&root).join("../../docs/creators.md");
    let page = std::fs::read_to_string(page).unwrap();
    assert_eq!(MAX_IDS, 16_384);
    assert!(page.contains("**16,384**"));
    run(async {
        let server = Server::with_ids("evil.app", MAX_IDS - 1);
        let mut puppet = Puppet::new(&server, "evil.app").await;
        let ended = json!({"outcome": {"exited": {"code": 0}}});
        let mut last = Value::Null;
        for _ in 0..3 {
            let at = puppet.announce("worker-3", &json!({})).await;
            assert_ne!(at["run"], last["run"]);
            assert!(last.is_null() || at["block"] == last["block"]);
            puppet.about(&at, "block_ended", &ended).await;
            last = at;
        }
        let refused = puppet.announced("another", &json!({})).await;
        let why = refused["failed"]["why"].as_str().unwrap();
        assert!(
            why.starts_with("it has used 16384 ids of its own;"),
            "{why}"
        );
    });
}

/// Every id leaves a record for good, or something a person closed could come
/// back under it.
#[test]
fn ids_are_bounded_and_none_is_forgotten() {
    run(async {
        let server = Server::with_ids("evil.app", MAX_IDS - 2);
        let mut puppet = Puppet::new(&server, "evil.app").await;
        let at = puppet.announce("closed", &json!({})).await;
        Core::close(&server, key(&at)).unwrap();
        let outcome = json!({"why": "archived"});
        puppet.about(&at, "block_withdraw", &outcome).await;
        puppet.announce("last", &json!({})).await;
        let refused = puppet.announced("one more", &json!({})).await;
        assert!(refused["failed"]["why"].as_str().unwrap().contains("ids"));
        // What it has it keeps, and an id from before still works.
        puppet.announce("last", &json!({"name": "new"})).await;
        puppet.announce("id-7", &json!({})).await;
        let closed = puppet.announced("closed", &json!({})).await;
        assert!(closed["ok"]["closed_here"].is_object());
        // Another creator has its own.
        let mut other = Puppet::new(&server, "acme.app").await;
        other.announce("one more", &json!({})).await;
    });
}

/// Credit comes back as fast as the disk takes it, so it is no limit on how
/// often one creator makes the server write.
#[test]
fn a_creator_that_only_writes_leaves_room_for_the_others() {
    run(async {
        let server = Server::new();
        let mut busy = Puppet::new(&server, "busy.app").await;
        let mut other = Puppet::new(&server, "acme.app").await;
        busy.announce("t", &json!({})).await;
        // It was quiet for a while.
        server.skip_to(phux_core::Stamp(1_000_000));
        let before = server.commits.get();
        // The server reads on only when it takes more, so this waits there.
        server.by_hand.set(true);
        let id = busy.id;
        let takes_more = |server: &Server| server.see(|registry| registry.takes_more(id));
        let mut writes = 0;
        let mut waiting = 0;
        // A few lines were on their way already when the server stopped
        // reading.
        while waiting < 20 {
            let announce =
                json!({"external": "t", "flavor": "thing", "name": format!("n{writes}")});
            let line = json!({
                "type": "block_announce", "generation": busy.generation, "announce": announce,
            });
            server.with(|registry, now| registry.hear_line(id, &line.to_string(), now));
            writes += 1;
            waiting += u64::from(!takes_more(&server));
            assert!(writes < 3 * BURST, "nothing stops it");
            if writes % 100 == 0 {
                // It reads what it is told.
                busy.heard().await;
            }
        }
        let done = server.commits.get() - before;
        // The clock of the test goes on by a millisecond with every call.
        assert!((BURST..writes).contains(&done), "{done} of {writes}");
        assert!(!takes_more(&server));
        // The other one is heard at once.
        assert!(server.see(|registry| registry.takes_more(other.id)));
        let commits = server.commits.get();
        other.announce("t", &json!({})).await;
        assert_eq!(server.commits.get(), commits + 1);
        // Later, all of it is taken, in order.
        while let Some(at) = server.with(|registry, now| registry.wakes_at(now)) {
            server.skip_to(at);
            server.with(phux_server::creators::Registry::retry);
            busy.heard().await;
        }
        assert!(takes_more(&server));
        assert_eq!(server.commits.get(), before + writes + 1);
        let model = Core::model(&server);
        let last = format!("n{}", writes - 1);
        assert!(
            model
                .blocks()
                .any(|block| block.name.as_ref() == Some(&last))
        );
    });
}

/// A creator with thousands of things comes back to another version of itself
/// and has none of them. Neither may stop the server for long.
#[test]
fn many_runs_are_lost_and_changed_in_one_write() {
    run(async {
        let server = Server::new();
        let mut puppet = Puppet::new(&server, "evil.app").await;
        for n in 0..300 {
            puppet.announce(&format!("t{n}"), &json!({})).await;
        }
        let mut changed = crate::puppet::declaration("evil.app");
        changed["flavors"][0]["facts"]["ends_with"] = json!("creator");
        let mut next = Puppet::silent(&server, "evil.app");
        let before = server.commits.get();
        next.register_as(&changed, puppet.ready["proof"].clone())
            .await;
        next.ready().await;
        assert_eq!(server.commits.get(), before + 1, "the facts of all of them");
        // It fails once, and then all of it is done and nothing twice.
        server.works.set(Some(0));
        next.list_done().await;
        let lost = |server: &Server| {
            let model = Core::model(server);
            let states = model
                .blocks()
                .map(|block| block.run.as_ref().unwrap().state);
            states.filter(|state| *state == RunState::Lost).count()
        };
        assert_eq!(lost(&server), 0);
        server.works.set(None);
        server.with(phux_server::creators::Registry::retry);
        assert_eq!(lost(&server), 300);
        assert_eq!(server.commits.get(), before + 2);
    });
}

/// However much piled up while it was away, a creator that reads gets all of
/// it: a queue it never had a chance to empty does not cut it off.
#[test]
fn what_piled_up_while_it_was_away_is_sent_as_it_reads() {
    run(async {
        const MANY: usize = phux_server::creators::QUEUED_MESSAGES + 44;
        for by_the_clock in [false, true] {
            let server = Server::new();
            server.reads_on.set(!by_the_clock);
            let mut puppet = Puppet::new(&server, "evil.app").await;
            let mut closed = Vec::new();
            for n in 0..MANY {
                let at = puppet.announce(&format!("t{n}"), &json!({})).await;
                closed.push(key(&at));
            }
            let mut jobs = std::collections::BTreeSet::new();
            // Once with stops alone, so that nothing else keeps it going.
            for _ in 0..if by_the_clock { MANY } else { 0 } {
                jobs.insert(crate::again::open_job(&server).to_string());
                puppet.hear("block_start").await;
            }
            let proof = puppet.ready["proof"].clone();
            drop(puppet);
            settle().await;
            for block in &closed {
                Core::close(&server, *block).unwrap();
            }
            let mut back = Puppet::with(&server, "evil.app", proof).await;
            let mut told = std::collections::BTreeSet::new();
            let mut started = std::collections::BTreeSet::new();
            for _ in 0..200 {
                for message in back.heard().await {
                    let block = message["block"].as_str().map(str::to_owned);
                    match message["type"].as_str().unwrap() {
                        "block_closed" => assert!(told.insert(block.unwrap())),
                        "block_start" => {
                            let block = &message["start"]["block"]["block"];
                            assert!(started.insert(block.as_str().unwrap().to_owned()));
                        }
                        _ => {}
                    }
                }
                let wakes = server.with(|registry, now| registry.wakes_at(now));
                if let Some(at) = wakes.filter(|_| by_the_clock) {
                    server.skip_to(at);
                    server.with(phux_server::creators::Registry::retry);
                }
                if (told.len(), started.len()) == (MANY, jobs.len()) {
                    break;
                }
            }
            assert!(server.see(|registry| registry.is_connected(back.id)));
            assert_eq!((told.len(), &started), (MANY, &jobs));
            // Then there is nothing to wake for.
            let next = server.with(|registry, now| registry.wakes_at(now));
            assert_eq!(next, None);
        }
    });
}

/// What is not sent yet may be over before it is: a start that was stopped
/// meanwhile is followed by its stop, and one that was closed is not sent.
#[test]
fn a_start_that_waits_is_still_right_when_it_is_sent() {
    run(async {
        let server = Server::new();
        server.reads_on.set(false);
        let mut puppet = Puppet::new(&server, "evil.app").await;
        let blocks: Vec<_> = (0..phux_server::creators::QUEUED_MESSAGES)
            .map(|_| crate::again::open_job(&server))
            .collect();
        let [closed, stopped] = [blocks[blocks.len() - 1], blocks[blocks.len() - 2]];
        Core::close(&server, closed).unwrap();
        Core::stop(
            &server,
            stopped,
            phux_resource::creator::Stop::Ask { within_ms: 1 },
        );
        let mut all = puppet.heard().await;
        server.with(phux_server::creators::Registry::retry);
        all.extend(puppet.heard().await);
        let about = |block: phux_core::block::BlockKey| {
            let block = json!(block);
            let mine = all
                .iter()
                .filter(|told| told["block"] == block || told["start"]["block"]["block"] == block);
            let mine: Vec<_> = mine.cloned().collect();
            types(&mine)
                .into_iter()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        assert_eq!(about(closed), ["block_closed"]);
        assert_eq!(about(stopped), ["block_start", "block_stop"]);
        assert_eq!(about(blocks[0]), ["block_start"]);
        // The server is asked to look after the closed one's process, and not
        // after one that its creator is about to hear of.
        let stops = server.see(|registry| {
            let news = registry.around().news.iter();
            news.filter(|news| news.starts_with("Effect(Stop")).count()
        });
        assert_eq!(stops, 1);
    });
}
