//! From the first word to the end of a run.

use phux_core::block::{MAX_SAVED_BYTES, RunState};
use phux_resource::creator::{Body, CallFailed, Input, InputAct, Stop, Tag, ToCreator};

use super::bench::{Bench, Checked, ensure, need, used, worked};
use crate::host::{Host, StartTrouble};
use crate::subject::{Form, On, Opens, Subject};

/// Nothing about a creator depends on when it is asked.
pub(super) async fn registers_the_same_way_twice<S: Subject>(bench: &mut Bench<S>) -> Checked {
    bench.connect().await?;
    let first = bench.host.declaration(&bench.name);
    ensure(first.is_some(), "it declared nothing")?;
    let generation = bench.host.generation(&bench.name);
    bench.cut();
    bench.connect().await?;
    ensure(
        first == bench.host.declaration(&bench.name),
        "it declared something else the second time",
    )?;
    ensure(
        generation < bench.host.generation(&bench.name),
        "it kept its old registration",
    )
}

/// A lost answer must not start a second program.
pub(super) async fn starts_once_however_often_it_is_asked<S: Subject>(
    bench: &mut Bench<S>,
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
    worked(bench.host.start_again(block, run).await)?;
    ensure(
        first == bench.host.run(block),
        "the second start gave another run",
    )?;
    ensure(began == bench.subject.began(), "it started another program")?;
    if bench.samples.comes_back {
        bench.subject.hand_over().await;
        bench.cut();
        bench.connect().await?;
        worked(bench.host.start_again(block, run).await)?;
        ensure(
            began == bench.subject.began(),
            "it started another program after it came back",
        )?;
    }
    bench.host.stop(block, Stop::Now);
    bench.end(block, run).await
}

/// The start arrives and its answer does not, or not even the start does.
/// Either way there is one run in the end, and it is seen.
pub(super) async fn starts_once_across_a_cut<S: Subject>(bench: &mut Bench<S>) -> Checked {
    let Opens { flavor, good, .. } = bench.opens()?;
    need(
        (bench.subject.form() == Form::Outside).then_some(()),
        "the server never loses a linked creator between two messages",
    )?;
    bench.connect().await?;
    for trouble in [StartTrouble::Undelivered, StartTrouble::Unanswered] {
        let before = bench.subject.began();
        bench.host.trouble_next_start(trouble);
        let name = bench.name.clone();
        let started = bench.host.open(&name, &flavor, good.clone(), None).await;
        ensure(started.is_err(), "the start was answered after all")?;
        bench.cut();
        bench.connect().await?;
        let runs = |host: &Host| {
            let blocks = host.blocks_of(&name);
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
pub(super) async fn heeds_only_its_own_registration_and_run<S: Subject>(
    bench: &mut Bench<S>,
) -> Checked {
    let (block, run) = bench.block().await?;
    let how = Stop::Now;
    bench
        .host
        .tell_overtaken(block, |at| ToCreator::BlockStop { at, how });
    if let Some(sample) = bench.samples.input.clone() {
        let old = sample.pieces.first().cloned().unwrap_or_default();
        bench
            .host
            .tell_overtaken(block, |at| ToCreator::BlockInput {
                at,
                input: plain(sample.format.clone(), old.clone()),
            });
    }
    let before = bench.host.fingerprint(&bench.name);
    bench.host.settle().await;
    ensure(
        bench.host.ended(block, run).is_none(),
        "it stopped a run nobody asked it to stop",
    )?;
    ensure(
        before == bench.host.fingerprint(&bench.name),
        "it did something it was told for another run",
    )?;
    let samples = bench.samples.reads.iter().chain(&bench.samples.calls);
    let sample = samples.filter(|sample| sample.on == On::Block).last();
    if let Some(sample) = sample {
        let answered = bench.host.call_overtaken(block, used(sample)).await;
        ensure(
            matches!(answered, Err(CallFailed::Refused { .. })),
            format!("a call for an old run got {answered:?}"),
        )?;
    }
    Ok(())
}

/// Nobody can see or stop it any more, so it may not go on by itself. What
/// was only announced may, and says so.
pub(super) async fn answers_for_what_was_closed_while_it_was_away<S: Subject>(
    bench: &mut Bench<S>,
) -> Checked {
    need(
        bench.samples.comes_back.then_some(()),
        "it holds nothing once cut off",
    )?;
    let (block, _) = bench.block().await?;
    bench.subject.hand_over().await;
    bench.cut();
    worked(bench.host.close(block))?;
    ensure(
        bench.host.owed_stops().len() == 1,
        "the host forgot what it closed",
    )?;
    bench.connect().await?;
    let settled = |host: &Host| {
        let settled = host.settled().into_iter();
        settled.rev().find(|(settled, _)| *settled == block)
    };
    let (_, how) = bench
        .host
        .until("it said what became of the run", settled)
        .await?;
    let ends = bench.samples.opens.is_none() || how == "block_ended";
    ensure(
        ends,
        format!("it was asked to run this, and only said {how}"),
    )?;
    bench.host.settle().await;
    let late = bench.host.late();
    bench.subject.stir();
    bench.host.settle().await;
    ensure(late == bench.host.late(), "it went on about it")
}

pub(super) async fn says_why_it_can_not_start<S: Subject>(bench: &mut Bench<S>) -> Checked {
    let Opens { flavor, bad, .. } = bench.opens()?;
    bench.connect().await?;
    let started = bench.host.open(&bench.name, &flavor, bad, None).await;
    match started {
        Ok(_) => ensure(false, "it started what it can't run"),
        Err(failed) if failed.stage.is_empty() || failed.why.is_empty() => {
            ensure(false, "it did not say why")
        }
        Err(_) => bench.a_block().await.map(|_| ()),
    }
}

/// A person decides after a review, so it must have no effect.
pub(super) async fn reviews_without_starting<S: Subject>(bench: &mut Bench<S>) -> Checked {
    let Opens { flavor, good, bad } = bench.opens()?;
    bench.connect().await?;
    let before = bench.host.blocks_of(&bench.name);
    let first = worked(bench.host.review(&bench.name, &flavor, good.clone()).await)?;
    let again = worked(bench.host.review(&bench.name, &flavor, good).await)?;
    ensure(first == again, "the same options got two reviews")?;
    let refused = bench.host.review(&bench.name, &flavor, bad).await;
    ensure(refused.is_err(), "it approved what it can't run")?;
    bench.host.settle().await;
    ensure(
        before == bench.host.blocks_of(&bench.name),
        "a review changed something",
    )?;
    let started = bench
        .host
        .open(&bench.name, &flavor, first.options, None)
        .await;
    worked(started).map(|_| ())
}

pub(super) async fn stops_when_asked_and_ends_once<S: Subject>(bench: &mut Bench<S>) -> Checked {
    bench.opens()?;
    let (block, run) = bench.block().await?;
    bench.host.stop(block, Stop::Ask { within_ms: 1000 });
    bench.end(block, run).await?;
    bench.subject.stir();
    bench.host.settle().await;
    ensure(
        bench.host.block(block).is_none(),
        "the block outlived its run",
    )
}

pub(super) async fn stops_at_once_when_told_to<S: Subject>(bench: &mut Bench<S>) -> Checked {
    bench.opens()?;
    let (block, run) = bench.block().await?;
    let (other, _) = bench.a_block().await?;
    bench.host.stop(block, Stop::Now);
    bench.end(block, run).await?;
    let state = bench.host.run(other).map(|run| run.state);
    ensure(
        state == Some(RunState::Running),
        "stopping one run ended another",
    )
}

pub(super) async fn saves_what_a_later_run_can_start_from<S: Subject>(
    bench: &mut Bench<S>,
) -> Checked {
    let Opens { flavor, good, .. } = bench.opens()?;
    let (block, _) = bench.block().await?;
    let saved = worked(bench.host.save(block).await)?;
    let size = saved.as_ref().map_or(0, |saved| saved.bytes.len());
    ensure(size <= MAX_SAVED_BYTES, "it saved too much")?;
    let started = bench
        .host
        .open(&bench.name, &flavor, good.clone(), saved)
        .await;
    worked(started)?;
    // What it asked to be kept is all there is once it is gone.
    if let Some(sample) = bench.samples.input.clone() {
        for body in sample.pieces {
            let format = sample.format.clone();
            bench.host.input(block, plain(format, body)).await?;
        }
        bench.host.settle().await;
    }
    if let Some(kept) = bench.host.kept(block) {
        let started = bench
            .host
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
    }
}
