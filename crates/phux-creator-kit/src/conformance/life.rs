//! From the first word to the end of a run.

use phux_core::block::{MAX_SAVED_BYTES, RunState};
use phux_resource::creator::{Body, CallFailed, Input, InputAct, Stop, Tag};

use super::bench::{Bench, Checked, ensure, need, used, worked};
use super::rig::Rig;
use crate::core::Core;
use crate::subject::{Form, On, Opens, Subject};
use crate::tap::{Overtaken, Trouble};

/// Nothing about a creator depends on when it is asked.
pub(super) async fn registers_the_same_way_twice<S: Subject, C: Core>(
    bench: &Bench<S, C>,
) -> Checked {
    bench.connect().await?;
    let first = bench.host.tap.declaration();
    ensure(first.is_some(), "it declared nothing")?;
    let generation = bench.host.tap.generation();
    bench.cut();
    bench.connect().await?;
    ensure(
        first == bench.host.tap.declaration(),
        "it declared something else the second time",
    )?;
    ensure(
        generation < bench.host.tap.generation(),
        "it kept its old registration",
    )
}

/// A lost answer must not start a second program.
pub(super) async fn starts_once_however_often_it_is_asked<S: Subject, C: Core>(
    bench: &Bench<S, C>,
) -> Checked {
    bench.opens()?;
    bench.connect().await?;
    let before = bench.subject.began();
    let (block, run) = bench.a_block().await?;
    let began = bench.subject.began();
    ensure(
        began == before.map(|before| before + 1),
        "it did not start one thing",
    )?;
    let first = bench.host.run(block);
    worked(bench.host.tap.start_again(block, run).await)?;
    ensure(
        first == bench.host.run(block),
        "the second start gave another run",
    )?;
    ensure(began == bench.subject.began(), "it started another program")?;
    if bench.samples.comes_back {
        bench.subject.hand_over().await;
        bench.cut();
        bench.connect().await?;
        worked(bench.host.tap.start_again(block, run).await)?;
        ensure(
            began == bench.subject.began(),
            "it started another program after it came back",
        )?;
    }
    bench.end(block, run, Stop::Now).await
}

/// The start arrives and its answer does not, or not even the start does.
/// Either way there is one run in the end, and it is seen.
pub(super) async fn starts_once_across_a_cut<S: Subject, C: Core>(bench: &Bench<S, C>) -> Checked {
    let Opens { flavor, good, .. } = bench.opens()?;
    need(
        (bench.subject.form() == Form::Outside).then_some(()),
        "the server never loses a linked creator between two messages",
    )?;
    bench.connect().await?;
    for trouble in [Trouble::StartUndelivered, Trouble::StartUnanswered] {
        let before = bench.subject.began();
        bench.host.tap.trouble(trouble);
        let name = bench.name.clone();
        let started = bench
            .host
            .core
            .open(&name, &flavor, good.clone(), None)
            .await;
        ensure(started.is_err(), "the start was answered after all")?;
        bench.cut();
        bench.connect().await?;
        let runs = |host: &Rig<C>| {
            let blocks = host.blocks();
            let mut runs = blocks.iter().filter_map(|block| block.run.as_ref());
            runs.all(|run| run.state == RunState::Running).then_some(())
        };
        let what = format!("{trouble:?}: the run was seen running");
        bench.host.until(&what, runs).await?;
        ensure(
            bench.subject.began() == before.map(|before| before + 1),
            format!("{trouble:?}: it did not start exactly one thing"),
        )?;
        ensure(bench.host.orphans().is_empty(), "nobody holds the run")?;
    }
    Ok(())
}

/// Commands that were overtaken on their way: one for a registration that is
/// over, and one for a run that is.
pub(super) async fn heeds_only_its_own_registration_and_run<S: Subject, C: Core>(
    bench: &Bench<S, C>,
) -> Checked {
    let (block, run) = bench.block().await?;
    let at = (block, run);
    let stop = Overtaken::Stop(Stop::Now);
    bench.host.tap.say_overtaken(at, &stop);
    if let Some(sample) = bench.samples.input.clone() {
        let old = sample.pieces.first().cloned().unwrap_or_default();
        let input = Overtaken::Input(plain(sample.format, old));
        bench.host.tap.say_overtaken(at, &input);
    }
    // Both were only just said, so nothing came of them yet.
    let before = bench.host.fingerprint();
    let (from, _) = bench.host.tap.said(0);
    bench.host.settle().await;
    ensure(
        bench.host.core.ended(block, run).is_none(),
        "it stopped a run nobody asked it to stop",
    )?;
    let (_, since) = bench.host.tap.said(from);
    ensure(
        before == bench.host.fingerprint(),
        format!("it did something it was told for another run: {since}"),
    )?;
    let samples = bench.samples.reads.iter().chain(&bench.samples.calls);
    let sample = samples.filter(|sample| sample.on == On::Block).last();
    if let Some(sample) = sample {
        let old = (block, phux_core::block::RunId(run.0 + 1000));
        let operation = bench.host.operation().to_string();
        let answered = bench.host.tap.call(old, used(sample), operation).await;
        ensure(
            matches!(answered, Err(CallFailed::Refused { .. })),
            format!("a call for an old run got {answered:?}"),
        )?;
    }
    Ok(())
}

/// Nobody can see or stop it any more, so it may not go on by itself. What
/// was only announced may, and says so.
pub(super) async fn answers_for_what_was_closed_while_it_was_away<S: Subject, C: Core>(
    bench: &Bench<S, C>,
) -> Checked {
    need(
        bench.samples.comes_back.then_some(()),
        "it holds nothing once cut off",
    )?;
    let (block, _) = bench.block().await?;
    bench.subject.hand_over().await;
    bench.cut();
    worked(bench.host.core.close(block))?;
    ensure(
        bench.host.owed_stops().len() == 1,
        "the host forgot what it closed",
    )?;
    bench.connect().await?;
    let how = bench.host.settled(block).await?;
    let ends = bench.samples.opens.is_none() || how == "block_ended";
    ensure(
        ends,
        format!("it was asked to run this, and only said {how}"),
    )?;
    bench.subject.stir();
    bench.host.settle().await;
    ensure(bench.host.tap.late() == 0, "it went on about it")
}

pub(super) async fn says_why_it_can_not_start<S: Subject, C: Core>(bench: &Bench<S, C>) -> Checked {
    let Opens { flavor, bad, .. } = bench.opens()?;
    bench.connect().await?;
    let started = bench.host.core.open(&bench.name, &flavor, bad, None).await;
    match started {
        Ok(_) => ensure(false, "it started what it can't run"),
        Err(failed) if failed.stage.is_empty() || failed.why.is_empty() => {
            ensure(false, "it did not say why")
        }
        Err(_) => bench.a_block().await.map(|_| ()),
    }
}

/// A person decides after a review, so it must have no effect.
pub(super) async fn reviews_without_starting<S: Subject, C: Core>(bench: &Bench<S, C>) -> Checked {
    let Opens { flavor, good, bad } = bench.opens()?;
    bench.connect().await?;
    let before = bench.host.blocks();
    let first = worked(
        bench
            .host
            .core
            .review(&bench.name, &flavor, good.clone())
            .await,
    )?;
    let again = worked(bench.host.core.review(&bench.name, &flavor, good).await)?;
    ensure(first == again, "the same options got two reviews")?;
    let refused = bench.host.core.review(&bench.name, &flavor, bad).await;
    ensure(refused.is_err(), "it approved what it can't run")?;
    bench.host.settle().await;
    ensure(before == bench.host.blocks(), "a review changed something")?;
    let started = bench
        .host
        .core
        .open(&bench.name, &flavor, first.options, None)
        .await;
    worked(started).map(|_| ())
}

pub(super) async fn stops_when_asked_and_ends_once<S: Subject, C: Core>(
    bench: &Bench<S, C>,
) -> Checked {
    bench.opens()?;
    let (block, run) = bench.block().await?;
    bench.end(block, run, Stop::Ask { within_ms: 1000 }).await?;
    bench.subject.stir();
    bench.host.settle().await;
    ensure(
        bench.host.block(block).is_none(),
        "the block outlived its run",
    )
}

pub(super) async fn stops_at_once_when_told_to<S: Subject, C: Core>(
    bench: &Bench<S, C>,
) -> Checked {
    bench.opens()?;
    let (block, run) = bench.block().await?;
    let (other, _) = bench.a_block().await?;
    bench.end(block, run, Stop::Now).await?;
    let state = bench.host.run(other).map(|run| run.state);
    ensure(
        state == Some(RunState::Running),
        "stopping one run ended another",
    )
}

pub(super) async fn saves_what_a_later_run_can_start_from<S: Subject, C: Core>(
    bench: &Bench<S, C>,
) -> Checked {
    let Opens { flavor, good, .. } = bench.opens()?;
    let (block, _) = bench.block().await?;
    let saved = worked(bench.host.core.save(block).await)?;
    let size = saved.as_ref().map_or(0, |saved| saved.bytes.len());
    ensure(size <= MAX_SAVED_BYTES, "it saved too much")?;
    let started = bench
        .host
        .core
        .open(&bench.name, &flavor, good.clone(), saved)
        .await;
    worked(started)?;
    // What it asked to be kept is all there is once it is gone.
    if let Some(sample) = bench.samples.input.clone() {
        for body in sample.pieces {
            let format = sample.format.clone();
            bench.host.core.input(block, plain(format, body)).await;
        }
        bench.host.settle().await;
    }
    if let Some(kept) = bench.host.core.heard(block).kept {
        let started = bench
            .host
            .core
            .open(&bench.name, &flavor, good, Some(kept))
            .await;
        worked(started)?;
    }
    Ok(())
}

const fn plain(format: Tag, body: Body) -> Input {
    Input {
        format,
        body,
        act: InputAct::Typed,
        operation: None,
        quiet_ms: None,
        for_reader: None,
    }
}

/// It said how a run ended, and core stopped before it wrote that down. The
/// run is offered as if it went on; the creator knows better.
pub(super) async fn says_again_how_a_run_ended<S: Subject, C: Core>(
    bench: &Bench<S, C>,
) -> Checked {
    bench.opens()?;
    need(
        (bench.subject.form() == Form::Outside).then_some(()),
        "the server never loses a linked creator between two messages",
    )?;
    let (block, run) = bench.block().await?;
    bench.host.tap.trouble(Trouble::EndUnheard);
    bench.host.core.stop(block, Stop::Now);
    let broken = |host: &Rig<C>| (!host.is_up()).then_some(());
    bench
        .host
        .until("it said that the run ended", broken)
        .await?;
    ensure(
        bench.host.core.ended(block, run).is_none(),
        "the end was heard after all",
    )?;
    bench.cut();
    bench.connect().await?;
    let ended = |host: &Rig<C>| host.core.ended(block, run);
    bench.host.until("it said the end again", ended).await?;
    ensure(
        bench
            .host
            .block(block)
            .is_none_or(|block| block.run.is_none_or(|run| run.state != RunState::Lost)),
        "a run that ended is lost",
    )
}

/// A person stopped it and nobody was there to be told, or the server died
/// before it could tell. The block is still there, and says that it stops.
pub(super) async fn stops_what_was_stopped_while_it_was_away<S: Subject, C: Core>(
    bench: &Bench<S, C>,
) -> Checked {
    bench.opens()?;
    need(
        bench.samples.comes_back.then_some(()),
        "it holds nothing once cut off",
    )?;
    let (block, run) = bench.block().await?;
    bench.subject.hand_over().await;
    bench.cut();
    bench.host.settle().await;
    bench.host.core.stop(block, Stop::Ask { within_ms: 1000 });
    let state = bench.host.run(block).map(|run| run.state);
    ensure(
        state == Some(RunState::Stopping),
        format!("the stop is not on record: {state:?}"),
    )?;
    bench.connect().await?;
    let ended = |host: &Rig<C>| host.core.ended(block, run);
    let what = "it ended what was stopped while it was away";
    bench.host.until(what, ended).await?;
    Ok(())
}
