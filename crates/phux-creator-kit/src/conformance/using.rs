//! What people and programs do with a block.

use phux_core::block::{Evidence, RunState};
use phux_resource::creator::{
    CallFailed, Delivery, Input, InputAct, InputVerdict, OpenView, Repeat,
};

use super::Stopped;
use super::bench::{Bench, Checked, ensure, need, used, worked};
use super::rig::Rig;
use crate::core::Core;
use crate::subject::{Form, On, Subject};

pub(super) async fn answers_every_read_and_changes_nothing<S: Subject, C: Core>(
    bench: &Bench<S, C>,
) -> Checked {
    let reads = bench.samples.reads.clone();
    need(reads.first(), "it has nothing to read")?;
    let (block, _) = bench.block().await?;
    let before = bench.host.fingerprint();
    let (from, _) = bench.host.tap.said(0);
    for sample in &reads {
        for _ in 0..2 {
            let read = match sample.on {
                On::Block => {
                    bench
                        .host
                        .core
                        .ask(&bench.name, Some(block), used(sample), None)
                        .await
                }
                On::Creator => {
                    bench
                        .host
                        .core
                        .ask(&bench.name, None, used(sample), None)
                        .await
                }
            };
            worked(read)?;
        }
    }
    bench.host.settle().await;
    let (_, since) = bench.host.tap.said(from);
    ensure(
        before == bench.host.fingerprint(),
        format!("a read changed something: {since}"),
    )
}

/// Every call leaves the same number of records, and none of them is
/// missing: not by count, and not by the creator's own numbers.
pub(super) async fn loses_no_record<S: Subject, C: Core>(bench: &Bench<S, C>) -> Checked {
    let sample = need(bench.samples.calls.clone(), "it has nothing to call")?;
    let log = need(bench.samples.called_log.clone(), "its calls leave no trace")?;
    let (block, _) = bench.block().await?;
    let mut counts = vec![bench.host.log(block, &log).len()];
    for _ in 0..12 {
        worked(bench.call(block, &sample, None).await)?;
        bench.host.settle().await;
        counts.push(bench.host.log(block, &log).len());
    }
    let grew: Vec<_> = counts.windows(2).map(|pair| pair[1] - pair[0]).collect();
    let even = grew.windows(2).all(|pair| pair[0] == pair[1]) && grew.first() != Some(&0);
    ensure(even, format!("the same call left {grew:?} records"))?;
    let gaps = bench.host.gaps(block, &log);
    ensure(gaps.is_empty(), format!("records are missing: {gaps:?}"))
}

/// Core repeats a call when it can't know whether the first arrived.
pub(super) async fn does_a_repeated_call_once<S: Subject, C: Core>(bench: &Bench<S, C>) -> Checked {
    let sample = need(bench.samples.calls.clone(), "it has nothing to call")?;
    let log = need(bench.samples.called_log.clone(), "its calls leave no trace")?;
    let (block, _) = bench.block().await?;
    let declared = bench.host.tap.declaration();
    let made_by = bench.host.block(block).map(|block| block.made_by.known);
    let spec = declared.and_then(|declared| {
        let flavor = declared.flavor(&made_by?.flavor)?;
        flavor.method(sample.method.as_str()).cloned()
    });
    let once = spec.is_some_and(|spec| spec.repeat == Repeat::Once);
    ensure(once, "the sample call is not declared to be done once")?;
    let before = bench.host.log(block, &log).len();
    let operation = bench.host.operation();
    let first = worked(bench.call(block, &sample, Some(operation)).await)?;
    let grew = |host: &Rig<C>| (host.log(block, &log).len() > before).then_some(());
    bench.host.until("the call left a record", grew).await?;
    bench.host.settle().await;
    let after = bench.host.log(block, &log).len();
    let again = worked(bench.call(block, &sample, Some(operation)).await)?;
    bench.host.settle().await;
    ensure(first == again, "the repeat got another answer")?;
    ensure(
        bench.host.log(block, &log).len() == after,
        "the repeat was done again",
    )?;
    worked(bench.call(block, &sample, None).await)?;
    let more = |host: &Rig<C>| (host.log(block, &log).len() > after).then_some(());
    bench.host.until("a new call left a record", more).await?;
    Ok(())
}

/// Core stops these, so one that arrives came through a fault. It gets an
/// answer and does no harm.
pub(super) async fn answers_a_method_it_does_not_have<S: Subject, C: Core>(
    bench: &Bench<S, C>,
) -> Checked {
    let (block, run) = bench.block().await?;
    let mut sample = bench
        .samples
        .reads
        .first()
        .or(bench.samples.calls.as_ref())
        .cloned();
    if let Some(sample) = &mut sample {
        sample.method = worked("no.such.method/9".parse())?;
    }
    let sample = need(sample, "it has no method at all")?;
    let operation = bench.host.operation().to_string();
    let refused = bench
        .host
        .tap
        .call((block, run), used(&sample), operation)
        .await;
    ensure(
        matches!(refused, Err(CallFailed::Refused { .. })),
        format!("it answered {refused:?}"),
    )
}

/// Permission in phux is not permission at the creator.
pub(super) async fn refuses_a_stranger_core_let_through<S: Subject, C: Core>(
    bench: &Bench<S, C>,
) -> Checked {
    let stranger = need(bench.samples.stranger.clone(), "it lets everyone in")?;
    let (block, _) = bench.block().await?;
    let samples = bench
        .samples
        .reads
        .iter()
        .chain(&bench.samples.calls)
        .cloned();
    for sample in samples.filter(|sample| sample.on == On::Block) {
        let mut use_ = used(&sample);
        use_.from = stranger.clone();
        let reads = bench
            .samples
            .reads
            .iter()
            .any(|read| read.method == sample.method);
        let result = if reads {
            bench
                .host
                .core
                .ask(&bench.name, Some(block), use_, None)
                .await
        } else {
            bench
                .host
                .core
                .ask(&bench.name, Some(block), use_, Some(bench.host.operation()))
                .await
        };
        ensure(
            matches!(result, Err(CallFailed::Refused { .. })),
            format!("{} let a stranger in", sample.method),
        )?;
    }
    Ok(())
}

/// The owner's name is no proof. Core says how it knows, and only what it
/// checked itself is worth anything.
pub(super) async fn believes_no_name_without_evidence<S: Subject, C: Core>(
    bench: &Bench<S, C>,
) -> Checked {
    need(bench.samples.stranger.as_ref(), "it lets everyone in")?;
    let (block, _) = bench.block().await?;
    let sample = bench.samples.calls.clone();
    let sample = need(sample, "it has nothing to call")?;
    let weak = [
        Evidence::Unconfirmed,
        Evidence::SameSession,
        Evidence::Imported,
        Evidence::Relayed {
            by: bench.host.core.model().host(),
        },
        Evidence::Vouched {
            by: bench.name.clone(),
        },
    ];
    for evidence in weak {
        let mut use_ = used(&sample);
        use_.from.evidence = evidence.clone().into();
        let operation = bench.host.operation();
        let result = bench
            .host
            .core
            .ask(&bench.name, Some(block), use_, Some(operation))
            .await;
        ensure(
            matches!(result, Err(CallFailed::Refused { .. })),
            format!("it took {evidence:?} for the owner"),
        )?;
    }
    Ok(())
}

pub(super) async fn takes_input_in_order<S: Subject, C: Core>(bench: &Bench<S, C>) -> Checked {
    let sample = need(bench.samples.input.clone(), "nothing is typed into it")?;
    let (block, _) = bench.block().await?;
    let last = sample.pieces.len().saturating_sub(1);
    for (n, body) in sample.pieces.iter().enumerate() {
        let input = Input {
            format: sample.format.clone(),
            body: body.clone(),
            act: InputAct::Typed,
            operation: (n == last).then(|| bench.host.operation()),
            quiet_ms: None,
            for_reader: None,
        };
        let verdict = bench.host.core.input(block, input).await;
        ensure(
            n != last || verdict == Some(InputVerdict::Taken),
            format!("the last piece was {verdict:?}"),
        )?;
    }
    let shown = |host: &Rig<C>| {
        let (_, bytes) = host.core.stream(block, &sample.output);
        let mut windows = bytes.windows(sample.shows.len().max(1));
        windows.any(|window| window == sample.shows).then_some(())
    };
    bench
        .host
        .until("what was typed showed, in order", shown)
        .await?;
    Ok(())
}

pub(super) async fn takes_a_size_and_goes_on<S: Subject, C: Core>(bench: &Bench<S, C>) -> Checked {
    let size = need(bench.samples.size, "it has no size")?;
    let (block, _) = bench.block().await?;
    bench.host.core.resize(block, size);
    let mut nothing = size;
    (nothing.width, nothing.height) = (0, 0);
    bench.host.core.resize(block, nothing);
    bench.host.settle().await;
    let state = bench.host.run(block).map(|run| run.state);
    ensure(state == Some(RunState::Running), "a size ended it")
}

/// A picture says which chunks are in it. One that is wrong about that shows
/// some output twice, or never.
pub(super) async fn serves_a_picture_of_its_stream<S: Subject, C: Core>(
    bench: &Bench<S, C>,
) -> Checked {
    let (block, _) = bench.block().await?;
    let made_by = bench.host.block(block).map(|block| block.made_by.known);
    let declared = bench.host.tap.declaration();
    let flavor = made_by.and_then(|by| declared?.flavor(&by.flavor).cloned());
    let mut outputs = flavor.into_iter().flat_map(|flavor| flavor.outputs);
    let stream = outputs.find(|output| output.delivery == Delivery::Stream);
    let stream = need(stream, "it has no stream")?;
    let view = |formats| OpenView {
        output: stream.name.clone(),
        formats,
        size: bench.samples.size,
        up: None,
    };
    let cut = worked(
        bench
            .host
            .core
            .view(block, view(stream.formats.clone()))
            .await,
    )?;
    ensure(
        stream.formats.contains(&cut.format),
        format!("a picture in {}", cut.format),
    )?;
    let (seq, _) = bench.host.core.stream(block, &stream.name);
    ensure(
        cut.after == seq,
        format!("the picture says {} and the stream is at {seq}", cut.after),
    )?;
    let odd = worked("no.such.format/9".parse())?;
    let refused = bench.host.core.view(block, view(vec![odd])).await;
    ensure(refused.is_err(), "it drew in a format it does not have")
}

/// The host is slow to read. The creator waits, and loses nothing.
pub(super) async fn keeps_to_its_credit<S: Subject, C: Core>(bench: &Bench<S, C>) -> Checked {
    if bench.subject.form() == Form::Linked {
        return Err(Stopped::Skipped(
            "linked creators need no credit".to_owned(),
        ));
    }
    let sample = need(bench.samples.calls.clone(), "it has nothing to call")?;
    let log = need(bench.samples.called_log.clone(), "its calls leave no trace")?;
    bench.host.tap.hold_credit(8 * 1024);
    let (block, _) = bench.block().await?;
    let before = bench.host.log(block, &log).len();
    let calls: Vec<_> = (0..CALLS)
        .map(|_| {
            let operation = bench.host.operation();
            let asked =
                bench
                    .host
                    .core
                    .ask(&bench.name, Some(block), used(&sample), Some(operation));
            tokio::task::spawn_local(asked)
        })
        .collect();
    // One that waits for credit answers nothing, so there is nothing to wait
    // for. If it is only slow, calls are open all the same.
    bench.host.pause().await;
    let held = calls.iter().filter(|call| !call.is_finished()).count();
    ensure(held > 0, "it was never held back")?;
    bench.host.tap.give_credit();
    for call in calls {
        worked(worked(call.await)?)?;
    }
    let all = |host: &Rig<C>| {
        let grew = host.log(block, &log).len() - before;
        (grew >= CALLS).then_some(())
    };
    bench.host.until("what was held back arrived", all).await?;
    let gaps = bench.host.gaps(block, &log);
    ensure(gaps.is_empty(), "something was lost while it waited")
}

/// More answers and records than 8 KiB hold, and fewer calls than a
/// connection may queue.
const CALLS: usize = 120;
