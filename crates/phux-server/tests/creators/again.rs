//! What a creator is told and offered each time it comes back.

use phux_core::block::{BlockKey, CreatorName, Op, RunState};
use phux_creator_kit::{Core, Restart};
use phux_resource::creator::{OpaqueText, Stop};
use serde_json::{Value, json};

use crate::core::{Server, new_block, nowhere, run};
use crate::puppet::{Puppet, generation, key, settle, state, types};

const NAME: &str = "evil.app";

/// Drop its connection and keep what it was told.
async fn leave(puppet: Puppet) -> Value {
    let proof = puppet.ready["proof"].clone();
    drop(puppet);
    settle().await;
    proof
}

/// A creator asks for the same run each time it comes back, and hears each
/// time that it has to stop, until it says that it ended.
#[test]
fn a_stop_is_said_again_until_the_run_is_over() {
    run(async {
        for by_id in [true, false] {
            for server_dies in [true, false] {
                let server = Server::new();
                let mut puppet = Puppet::new(&server, NAME).await;
                let at = puppet.announce("t", &json!({})).await;
                let mut proof = if server_dies {
                    // Stored, and nobody hears it.
                    let proof = puppet.ready["proof"].clone();
                    Core::stop(&server, key(&at), Stop::Ask { within_ms: 1 });
                    Core::restart(&server, Restart::Cold).await.unwrap();
                    proof
                } else {
                    let proof = leave(puppet).await;
                    Core::stop(&server, key(&at), Stop::Ask { within_ms: 1 });
                    proof
                };
                let take_back = async |puppet: &mut Puppet| {
                    if by_id {
                        puppet.announce("t", &json!({})).await;
                    } else {
                        puppet.about(&at, "run_resumed", &json!({})).await;
                        puppet.hear("run_answered").await;
                    }
                    puppet.hear("block_stop").await
                };
                for _ in 0..2 {
                    let mut back = Puppet::silent(&server, NAME);
                    back.register(NAME, proof).await;
                    back.ready().await;
                    assert_eq!(state(&server, key(&at)), Some(RunState::Stopping));
                    let told = take_back(&mut back).await;
                    back.list_done().await;
                    assert_eq!(told["run"], at["run"]);
                    assert_eq!(told["generation"], back.generation);
                    proof = leave(back).await;
                }
                let mut last = Puppet::silent(&server, NAME);
                last.register(NAME, proof).await;
                last.ready().await;
                take_back(&mut last).await;
                last.list_done().await;
                let ended = json!({"outcome": {"exited": {"code": 0}}});
                last.about(&at, "block_ended", &ended).await;
                let mut after = last.again(&server, NAME).await;
                assert_eq!(after.ready["runs"], json!([]));
                assert_eq!(after.heard().await, Vec::<Value>::new());
            }
        }
    });
}

pub fn open_job(server: &Server) -> BlockKey {
    let name: CreatorName = NAME.parse().unwrap();
    let options = json!({"format": "x/1", "bytes": ""});
    let options = serde_json::from_value::<OpaqueText>(options).unwrap().0;
    let new = new_block(&name, &"job".parse().unwrap(), &options);
    let op = Op::Open {
        block: Box::new(new),
        at: nowhere(),
        on: None,
    };
    let opened = server.ask_with(op, vec![options], None).unwrap();
    opened.reply.blocks[0].block
}

/// After a cancelled proof nobody can prove what is whose. The first to
/// register answers for all of it, and it is its own from then on.
#[test]
fn a_cancelled_line_is_answered_for_by_the_next_one() {
    run(async {
        for is_connected in [true, false] {
            for has_it in [true, false] {
                let server = Server::new();
                let mut puppet = Puppet::new(&server, NAME).await;
                let at = puppet.announce("t", &json!({})).await;
                let mut kept = Some(puppet);
                if !is_connected {
                    leave(kept.take().unwrap()).await;
                }
                let name: CreatorName = NAME.parse().unwrap();
                server.with(|registry, _| registry.cancel_proofs(&name).unwrap());
                let mut anew = Puppet::silent(&server, NAME);
                anew.register(NAME, Value::Null).await;
                anew.ready().await;
                assert_eq!(anew.ready["runs"].as_array().unwrap().len(), 1);
                if has_it {
                    anew.announce("t", &json!({})).await;
                }
                anew.list_done().await;
                let expected = if has_it {
                    RunState::Running
                } else {
                    RunState::Lost
                };
                assert_eq!(state(&server, key(&at)), Some(expected));
                // With its new proof it is offered it again, and may lose it.
                let next = anew.again(&server, NAME).await;
                assert_eq!(next.ready["runs"].as_array().unwrap().len(), 1);
                assert_eq!(state(&server, key(&at)), Some(RunState::Lost));
            }
        }
    });
}

#[test]
fn a_start_nobody_confirmed_is_asked_of_the_next_line() {
    run(async {
        let server = Server::new();
        let mut puppet = Puppet::new(&server, NAME).await;
        let block = open_job(&server);
        puppet.hear("block_start").await;
        let name: CreatorName = NAME.parse().unwrap();
        server.with(|registry, _| registry.cancel_proofs(&name).unwrap());
        let mut anew = Puppet::new(&server, NAME).await;
        let start = anew.hear("block_start").await;
        assert_eq!(start["generation"], anew.generation);
        assert_eq!(generation(&server, block), anew.generation);
        assert_eq!(state(&server, block), Some(RunState::Starting));
    });
}

/// It lost the file with its proof. What it takes back is its own under the
/// new proof too, and whoever still has the old one gets it back.
#[test]
fn a_creator_that_lost_its_proof_has_its_runs_under_the_new_one() {
    run(async {
        for lists_it in [true, false] {
            let server = Server::new();
            let mut puppet = Puppet::new(&server, NAME).await;
            let at = puppet.announce("t", &json!({})).await;
            let old = leave(puppet).await;
            let mut anew = Puppet::new(&server, NAME).await;
            // The old one may only be away, so nothing is lost yet.
            assert_eq!(state(&server, key(&at)), Some(RunState::Running));
            anew.announce("t", &json!({})).await;
            let mut next = Puppet::silent(&server, NAME);
            next.register(NAME, anew.ready["proof"].clone()).await;
            next.ready().await;
            assert_eq!(next.ready["runs"].as_array().unwrap().len(), 1);
            if lists_it {
                next.announce("t", &json!({})).await;
            }
            next.list_done().await;
            let expected = if lists_it {
                RunState::Running
            } else {
                RunState::Lost
            };
            assert_eq!(state(&server, key(&at)), Some(expected));
            let mut back = Puppet::with(&server, NAME, old).await;
            assert_eq!(back.ready["runs"].as_array().unwrap().len(), 1);
            back.announce("t", &json!({})).await;
            assert_eq!(generation(&server, key(&at)), back.generation);
            let told = next.heard().await;
            assert_eq!(types(&told).contains(&"run_answered"), lists_it, "{told:?}");
        }
    });
}

/// What the next one took after a cancelled proof is its own like anything it
/// began: a stranger may have it only while it is away.
#[test]
fn what_was_taken_over_is_given_back_like_its_own() {
    run(async {
        let server = Server::new();
        let mut puppet = Puppet::new(&server, NAME).await;
        let at = puppet.announce("t", &json!({})).await;
        let name: CreatorName = NAME.parse().unwrap();
        server.with(|registry, _| registry.cancel_proofs(&name).unwrap());
        let mut heir = Puppet::silent(&server, NAME);
        heir.register(NAME, Value::Null).await;
        heir.ready().await;
        heir.announce("t", &json!({})).await;
        heir.list_done().await;
        let proof = leave(heir).await;
        let mut stranger = Puppet::new(&server, NAME).await;
        stranger.announce("t", &json!({})).await;
        assert_eq!(generation(&server, key(&at)), stranger.generation);
        let mut back = Puppet::with(&server, NAME, proof).await;
        assert_eq!(back.ready["runs"].as_array().unwrap().len(), 1);
        back.announce("t", &json!({})).await;
        assert_eq!(generation(&server, key(&at)), back.generation);
    });
}

/// The first instance came back without a run, so a second one took it. When
/// a person closes it, only the one that has it can end it: what the other
/// says would settle the stop while the run goes on.
#[test]
fn a_stop_goes_to_whoever_holds_the_run_and_to_nobody_else() {
    run(async {
        let server = Server::new();
        let mut first = Puppet::new(&server, NAME).await;
        let at = first.announce("t", &json!({})).await;
        let proof = leave(first).await;
        let mut first = Puppet::with(&server, NAME, proof).await;
        assert_eq!(state(&server, key(&at)), Some(RunState::Lost));
        let mut second = Puppet::new(&server, NAME).await;
        second.announce("t", &json!({})).await;
        first.heard().await;
        Core::close(&server, key(&at)).unwrap();
        assert_eq!(first.heard().await, Vec::<Value>::new());
        let told = second.hear("block_closed").await;
        assert_eq!((&told["block"], &told["run"]), (&at["block"], &at["run"]));
        // The first one's word settles nothing.
        let ended = json!({"outcome": {"exited": {"code": 0}}});
        first.about(&at, "block_ended", &ended).await;
        first.heard().await;
        assert_eq!(Core::model(&server).stops().count(), 1);
        // Once the holder is gone, anyone with a claim may answer for it.
        drop(second);
        settle().await;
        let mut back = first.again(&server, NAME).await;
        back.hear("block_closed").await;
        back.about(&at, "block_ended", &ended).await;
        settle().await;
        assert_eq!(Core::model(&server).stops().count(), 0);
    });
}
