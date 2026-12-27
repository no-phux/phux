//! A key that starts one block: what it is good for, and what stays the
//! owner's while there is one.

use phux_core::block::RunState;
use phux_creator_kit::toy::Echo;

use super::site::SOON;
use super::*;
use crate::policy::ConnectionGrant;
use crate::server2::rights::tests::guest::{LINE, Place, change, reason, why};
use crate::server2::rights::tests::stopped::{ended, run_of, runs_again, runs_with, stop, until};

/// Only the owner says that a command runs again, or a key that they gave for
/// that very block.
#[tokio::test(start_paused = true)]
async fn it_starts_what_the_owner_left_there() -> Tested {
    local(async {
        let place = Place::new().await?;
        let block = ended(&place, LINE, "ask first").await?;
        let this = format!("create,observe@resource:{block}");
        let session = place.ours;
        for (scope, says) in [
            ("*@global".to_owned(), "needs_owner"),
            ("create,observe@host".to_owned(), "needs_owner"),
            (format!("create,observe@session:{session}"), "needs_owner"),
            (format!("observe,input@resource:{block}"), "not_allowed"),
        ] {
            let mut guest = place.guest(&[&scope])?;
            let answer = guest.apply(&runs_again(&place, block)?).await?;
            assert_eq!(reason(answer), says, "{scope}");
        }
        // Nor one that a program in a block uses.
        let mut inside = place.guest(&[&this])?;
        inside.sits_in(block);
        let answer = inside.apply(&runs_again(&place, block)?).await?;
        assert_eq!(reason(answer), "needs_owner");

        let mut key = place.guest(&[&this])?;
        let answer = key.apply(&runs_again(&place, block)?).await?;
        assert_eq!(reason(answer), "done");
        until(&place, block, RunState::Running).await;
        Ok(())
    })
    .await
}

/// They gave it for what was there.
#[tokio::test(start_paused = true)]
async fn only_the_owner_puts_something_else_there() -> Tested {
    local(async {
        let site = Site::new().await?;
        let place = &site.place;
        let block = ended(place, LINE, "theirs").await?;
        let scope = |verbs: &str| format!("{verbs}@resource:{block}");
        let (_, id) = site.pair("starts", &[&scope("create,observe")])?;
        let mine = || Some(Echo::options("mine"));

        let mut all = place.guest(&["*@global"])?;
        let no = all.apply(&runs_with(place, block, mine())?).await?;
        let no = no.err().ok_or("it did")?;
        assert_eq!(why(&no), "a_key_starts_it");
        assert!(no.message.contains(&id), "{}", no.message);
        assert!(no.message.contains("phux pair ls"), "{}", no.message);
        // Who may not start it hears of no key.
        let mut looks = place.guest(&[&scope("observe")])?;
        let no = looks.apply(&runs_with(place, block, mine())?).await?;
        assert_eq!(reason(no), "not_allowed");

        let mut owner = place.join(&ConnectionGrant::owner());
        let puts = owner.apply(&runs_with(place, block, mine())?).await?;
        assert_eq!(reason(puts), "done");
        until(place, block, RunState::Running).await;
        stop(place, block).await?;

        // Nor when nobody can say who has one.
        let registry = &site.paths.registry;
        let kept = std::fs::read(registry)?;
        std::fs::write(registry, "{")?;
        let no = all.apply(&runs_with(place, block, mine())?).await?;
        assert_eq!(reason(no), "a_key_starts_it");
        std::fs::write(registry, kept)?;

        WorkloadRegistry::revoke(registry, &id)?;
        let puts = all.apply(&runs_with(place, block, mine())?).await?;
        assert_eq!(reason(puts), "done");
        Ok(())
    })
    .await
}

/// Whoever loses the key while its creator still says what would run has
/// started nothing.
#[tokio::test(start_paused = true)]
async fn a_key_that_is_taken_back_starts_nothing_that_waits() -> Tested {
    local(async {
        let site = Site::new().await?;
        let place = &site.place;
        let block = ended(place, LINE, "ask first").await?;
        let scope = format!("create,observe@resource:{block}");
        let run = run_of(place, block);
        for (name, is_taken_back) in [("loses it", true), ("has it", false)] {
            let (dial, id) = site.pair(name, &[&scope])?;
            let mut far = Far::dial(&dial).await?;
            far.greet().await?;
            let goes_on = place.holds_back()?;
            far.send(change(&runs_again(place, block)?, 1)?).await?;
            let waits = |server: &Server| server.clients.values().any(|one| one.calls == 1);
            assert!(place.host.until(SOON, waits).await, "{name}");
            if is_taken_back {
                WorkloadRegistry::revoke(&site.paths.registry, &id)?;
                let (heard, reason) = far.last().await?;
                let is_told =
                    |one: &ToClient| matches!(one, ToClient::AppliedOk(_) | ToClient::Failed(_));
                assert!(!heard.iter().any(is_told), "{heard:?}");
                assert_eq!(reason, Some(DetachReason::AuthorizationRevoked));
                goes_on();
                let ran = |server: &Server| {
                    let row = server.known.block(block);
                    row.and_then(|row| row.run.as_ref()).map(|run| run.id) != run
                };
                assert!(!place.host.until(SOON, ran).await, "{name}");
            } else {
                goes_on();
                assert_eq!(far.answer().await?, "done");
                assert_ne!(run_of(place, block), run, "{name}");
            }
        }
        Ok(())
    })
    .await
}

/// What an earlier run left does not say how the next one begins.
#[tokio::test(start_paused = true)]
async fn each_run_begins_as_the_block_was_made() -> Tested {
    local(async {
        let site = Site::new().await?;
        let place = &site.place;
        let block = ended(place, LINE, "made ").await?;
        let mut owner = place.join(&ConnectionGrant::owner());
        // The toy keeps each whole line that is typed into it.
        for (key, begins) in [(None, "made typed\n"), (Some("starts"), "made ")] {
            let scope = format!("create,observe@resource:{block}");
            key.map(|key| site.pair(key, &[&scope])).transpose()?;
            for shown in [None, Some(begins)] {
                let done = owner.apply(&runs_again(place, block)?).await?;
                assert_eq!(reason(done), "done");
                until(place, block, RunState::Running).await;
                let stream = owner.view(block).await?.map_err(|no| no.message)?;
                if let Some(shown) = shown {
                    let heard = owner
                        .until(|one| matches!(one, ToClient::CutReady(_)))
                        .await?;
                    assert_eq!(text(&heard), shown, "{key:?}");
                }
                owner.types(stream, "typed\n");
                let is_typed = |one: &ToClient| {
                    matches!(one, ToClient::Output(out) if out.bytes.0.ends_with(b"typed\n"))
                };
                owner.until(is_typed).await?;
                stop(place, block).await?;
                owner.heard()?;
            }
        }
        Ok(())
    })
    .await
}

fn text(heard: &[ToClient]) -> String {
    let chunks = heard.iter().filter_map(|one| match one {
        ToClient::CutChunk(chunk) => Some(String::from_utf8_lossy(&chunk.bytes.0)),
        _ => None,
    });
    chunks.collect()
}
