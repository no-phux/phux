//! Going away and coming back.

use std::collections::BTreeMap;

use phux_core::block::{BlockKey, RunId, RunState};
use serde_json::json;

use super::bench::{Bench, Checked, ensure, need, worked};
use crate::host::{Host, Restart};
use crate::subject::{Form, Subject};

/// Every running block of the creator, and its run.
fn runs(host: &Host, bench: &Bench<impl Subject>) -> BTreeMap<BlockKey, RunId> {
    let blocks = host.blocks_of(&bench.name);
    let runs = blocks.iter().filter_map(|block| {
        let run = block.run.as_ref()?;
        (run.state == RunState::Running).then_some((block.key, run.id))
    });
    runs.collect()
}

/// It disappears without a word, twice: once alone, and once with the server.
pub(super) async fn comes_back_to_the_same_blocks<S: Subject>(bench: &mut Bench<S>) -> Checked {
    need(
        bench.samples.comes_back.then_some(()),
        "it holds nothing once cut off",
    )?;
    let (block, _) = bench.block().await?;
    worked(bench.host.place(block))?;
    let place = bench.host.model().place(block);
    let before = runs(&bench.host, bench);
    for restart in [false, true] {
        let generation = bench.host.generation(&bench.name);
        bench.subject.hand_over().await;
        bench.cut();
        bench.host.settle().await;
        if restart {
            worked(bench.host.restart(Restart::Upgrade, |_| ()))?;
        }
        ensure(!bench.host.is_up(&bench.name), "it never went away")?;
        ensure(
            runs(&bench.host, bench) == before,
            "going away changed its blocks",
        )?;
        bench.connect().await?;
        ensure(
            runs(&bench.host, bench) == before,
            "it came back to other blocks, or not to all of them",
        )?;
        ensure(
            bench.host.model().place(block) == place,
            "coming back moved a block",
        )?;
        let now = bench.host.generation(&bench.name);
        ensure(now > generation, "it came back under its old registration")?;
        let held = bench.host.run(block).map(|run| run.generation);
        ensure(held == now, "it did not take its run back")?;
    }
    bench.subject.stir();
    Ok(())
}

/// A record whose arrival was in doubt is sent again under its own number.
pub(super) async fn repeats_no_record_after_it_comes_back<S: Subject>(
    bench: &mut Bench<S>,
) -> Checked {
    need(
        bench.samples.comes_back.then_some(()),
        "it holds nothing once cut off",
    )?;
    let sample = need(bench.samples.calls.clone(), "it has nothing to call")?;
    let log = need(bench.samples.called_log.clone(), "its calls leave no trace")?;
    let (block, _) = bench.block().await?;
    worked(bench.call(block, &sample, None).await)?;
    bench.host.settle().await;
    let before = bench.host.log(block, log.as_str());
    ensure(!before.is_empty(), "the call left no record")?;
    bench.subject.hand_over().await;
    bench.cut();
    bench.connect().await?;
    bench.host.settle().await;
    ensure(
        bench.host.log(block, log.as_str()) == before,
        "coming back changed what was already said",
    )?;
    worked(bench.call(block, &sample, None).await)?;
    let more = |host: &Host| (host.log(block, log.as_str()).len() > before.len()).then_some(());
    bench.host.until("it went on where it was", more).await?;
    Ok(())
}

/// Closing something here is a person's word, and reconnecting is not.
pub(super) async fn leaves_alone_what_was_closed_here<S: Subject>(bench: &mut Bench<S>) -> Checked {
    need(
        bench.samples.announces.then_some(()),
        "it announces nothing",
    )?;
    let (block, _) = bench.block().await?;
    worked(bench.host.close(block))?;
    bench.host.settle().await;
    let late = bench.host.late();
    for back in [false, true] {
        if back {
            bench.subject.hand_over().await;
            bench.cut();
            bench.connect().await?;
        }
        bench.subject.stir();
        bench.host.settle().await;
        ensure(
            bench.host.late() == late,
            "it went on about a block that was closed here",
        )?;
        ensure(
            bench.host.block(block).is_none(),
            "a closed block came back by itself",
        )?;
    }
    Ok(())
}

/// The first message or field a newer host adds must not end the connection.
pub(super) async fn goes_on_beside_a_newer_host<S: Subject>(bench: &mut Bench<S>) -> Checked {
    let (block, _) = bench.block().await?;
    let sing = json!({"type": "block_sing", "block": block, "song": 3, "request": 90_000});
    bench.host.send_raw(&bench.name, sing.to_string());
    let said = |host: &Host| {
        host.unknown()
            .contains(&"block_sing".to_owned())
            .then_some(())
    };
    bench
        .host
        .until("it said it does not know a message", said)
        .await?;
    let credit = json!({"type": "credit", "bytes": 1, "currency": "phuxes"});
    bench.host.send_raw(&bench.name, credit.to_string());
    bench.host.settle().await;
    ensure(
        bench.host.is_up(&bench.name),
        "a field it does not know ended it",
    )?;
    let state = bench.host.run(block).map(|run| run.state);
    ensure(
        state == Some(RunState::Running),
        "a newer host ended its run",
    )
}

/// Core has not noticed that the old connection is dead, and may not for
/// minutes. The creator is back all the same.
pub(super) async fn takes_over_from_itself<S: Subject>(bench: &mut Bench<S>) -> Checked {
    let outside = bench.subject.form() == Form::Outside;
    need(
        (outside && bench.samples.comes_back).then_some(()),
        "it never registers twice at once",
    )?;
    let (block, _) = bench.block().await?;
    let before = runs(&bench.host, bench);
    let old = bench.leave_open();
    bench.connect().await?;
    ensure(
        old.is_none_or(|old| !bench.host.is_connected(&old)),
        "the old connection is still believed",
    )?;
    ensure(runs(&bench.host, bench) == before, "it lost something")?;
    let held = bench.host.run(block).map(|run| run.generation);
    ensure(
        held == bench.host.generation(&bench.name),
        "it did not get its run back",
    )?;
    ensure(bench.host.orphans().is_empty(), "nobody holds a run")
}

/// A connection can break after any message. However often it does, every
/// run is held or known to be lost in the end, and none is two.
pub(super) async fn returns_from_a_cut_after_any_message<S: Subject>(
    bench: &mut Bench<S>,
) -> Checked {
    let outside = bench.subject.form() == Form::Outside;
    need(
        (outside && bench.samples.comes_back).then_some(()),
        "it is never cut between two messages",
    )?;
    bench.block().await?;
    bench.host.settle().await;
    let before = runs(&bench.host, bench);
    bench.cut();
    for lines in 1..=12 {
        bench.connect_until(lines).await;
        ensure(
            runs(&bench.host, bench).len() <= before.len(),
            format!("a cut after {lines} lines made another block"),
        )?;
    }
    bench.connect().await?;
    ensure(
        runs(&bench.host, bench) == before,
        "it did not get back everything it had",
    )?;
    ensure(bench.host.orphans().is_empty(), "nobody holds a run")
}

/// It stops being shared while nobody is connected. Leaving it out of the
/// list would keep its name in phux.
pub(super) async fn leaves_no_name_when_it_goes_private<S: Subject>(
    bench: &mut Bench<S>,
) -> Checked {
    need(
        bench.samples.announces.then_some(()),
        "it announces nothing",
    )?;
    bench.block().await?;
    for connected in [true, false] {
        if !connected {
            bench.subject.hand_over().await;
            bench.cut();
        }
        let private = bench.subject.go_private();
        let (id, name) = need(private, "nothing it has can go private")?;
        if !connected {
            bench.connect().await?;
        }
        bench.host.settle().await;
        let model = bench.host.model();
        let row = model.external(&bench.name, &id);
        ensure(
            row.is_none_or(|row| model.block(row.block).is_none()),
            format!("{id} is still shown"),
        )?;
        let stored = worked(bench.host.stored())?;
        let live = bench.host.fingerprint(&bench.name);
        ensure(
            !format!("{stored:?} {live}").contains(&name),
            format!("{name:?} is still written down"),
        )?;
    }
    Ok(())
}
