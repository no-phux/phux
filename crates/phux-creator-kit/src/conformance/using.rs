//! What people and programs do with a block.

use phux_core::block::{Evidence, RunState};
use phux_resource::creator::{
    CallFailed, Delivery, Input, InputAct, InputVerdict, OpenView, Repeat,
};

use super::Stopped;
use super::bench::{Bench, Checked, ensure, need, used, worked};
use crate::host::Host;
use crate::subject::{Form, On, Subject};

pub(super) async fn answers_every_read_and_changes_nothing<S: Subject>(
    bench: &mut Bench<S>,
) -> Checked {
    let reads = bench.samples.reads.clone();
    need(reads.first(), "it has nothing to read")?;
    let (block, _) = bench.block().await?;
    bench.host.settle().await;
    let before = bench.host.fingerprint(&bench.name);
    for sample in &reads {
        for _ in 0..2 {
            let read = match sample.on {
                On::Block => bench.host.read(block, used(sample)).await,
                On::Creator => bench.host.ask_of(&bench.name, used(sample), None).await,
            };
            worked(read)?;
        }
    }
    bench.host.settle().await;
    ensure(
        before == bench.host.fingerprint(&bench.name),
        "a read changed something",
    )
}

/// Every call leaves the same number of records, and none of them is
/// missing: not by count, and not by the creator's own numbers.
pub(super) async fn loses_no_record<S: Subject>(bench: &mut Bench<S>) -> Checked {
    let sample = need(bench.samples.calls.clone(), "it has nothing to call")?;
    let log = need(bench.samples.called_log.clone(), "its calls leave no trace")?;
    let (block, _) = bench.block().await?;
    bench.host.settle().await;
    let mut counts = vec![bench.host.log(block, log.as_str()).len()];
    for _ in 0..12 {
        worked(bench.call(block, &sample, None).await)?;
        bench.host.settle().await;
        counts.push(bench.host.log(block, log.as_str()).len());
    }
    let grew: Vec<_> = counts.windows(2).map(|pair| pair[1] - pair[0]).collect();
    let even = grew.windows(2).all(|pair| pair[0] == pair[1]) && grew.first() != Some(&0);
    ensure(even, format!("the same call left {grew:?} records"))?;
    let gaps = bench.host.gaps(block, log.as_str());
    ensure(gaps.is_empty(), format!("records are missing: {gaps:?}"))
}

/// Core repeats a call when it can't know whether the first arrived.
pub(super) async fn does_a_repeated_call_once<S: Subject>(bench: &mut Bench<S>) -> Checked {
    let sample = need(bench.samples.calls.clone(), "it has nothing to call")?;
    let log = need(bench.samples.called_log.clone(), "its calls leave no trace")?;
    let (block, _) = bench.block().await?;
    let declared = bench.host.declaration(&bench.name);
    let made_by = bench.host.block(block).map(|block| block.made_by.known);
    let spec = declared.and_then(|declared| {
        let flavor = declared.flavor(&made_by?.flavor)?;
        flavor.method(sample.method.as_str()).cloned()
    });
    let once = spec.is_some_and(|spec| spec.repeat == Repeat::Once);
    ensure(once, "the sample call is not declared to be done once")?;
    let before = bench.host.log(block, log.as_str()).len();
    let operation = bench.host.operation();
    let first = worked(bench.call(block, &sample, Some(operation)).await)?;
    let grew = |host: &Host| (host.log(block, log.as_str()).len() > before).then_some(());
    bench.host.until("the call left a record", grew).await?;
    bench.host.settle().await;
    let after = bench.host.log(block, log.as_str()).len();
    let again = worked(bench.call(block, &sample, Some(operation)).await)?;
    bench.host.settle().await;
    ensure(first == again, "the repeat got another answer")?;
    ensure(
        bench.host.log(block, log.as_str()).len() == after,
        "the repeat was done again",
    )?;
    worked(bench.call(block, &sample, None).await)?;
    let more = |host: &Host| (host.log(block, log.as_str()).len() > after).then_some(());
    bench.host.until("a new call left a record", more).await?;
    Ok(())
}

/// Core stops these, so one that arrives came through a fault. It gets an
/// answer and does no harm.
pub(super) async fn answers_a_method_it_does_not_have<S: Subject>(bench: &mut Bench<S>) -> Checked {
    let (block, _) = bench.block().await?;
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
    let refused = bench.host.call_undeclared(block, used(&sample)).await;
    ensure(
        matches!(refused, Err(CallFailed::Refused { .. })),
        format!("it answered {refused:?}"),
    )
}

/// Permission in phux is not permission at the creator.
pub(super) async fn refuses_a_stranger_core_let_through<S: Subject>(
    bench: &mut Bench<S>,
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
            bench.host.read(block, use_).await
        } else {
            bench.host.call(block, use_, bench.host.operation()).await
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
pub(super) async fn believes_no_name_without_evidence<S: Subject>(bench: &mut Bench<S>) -> Checked {
    need(bench.samples.stranger.as_ref(), "it lets everyone in")?;
    let (block, _) = bench.block().await?;
    let sample = bench.samples.calls.clone();
    let sample = need(sample, "it has nothing to call")?;
    let weak = [
        Evidence::Unconfirmed,
        Evidence::SameSession,
        Evidence::Imported,
        Evidence::Relayed {
            by: bench.host.model().host(),
        },
        Evidence::Vouched {
            by: bench.name.clone(),
        },
    ];
    for evidence in weak {
        let mut use_ = used(&sample);
        use_.from.evidence = evidence.clone().into();
        let operation = bench.host.operation();
        let result = bench.host.call(block, use_, operation).await;
        ensure(
            matches!(result, Err(CallFailed::Refused { .. })),
            format!("it took {evidence:?} for the owner"),
        )?;
    }
    Ok(())
}

pub(super) async fn takes_input_in_order<S: Subject>(bench: &mut Bench<S>) -> Checked {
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
        };
        let verdict = bench.host.input(block, input).await?;
        ensure(
            n != last || verdict == Some(InputVerdict::Taken),
            format!("the last piece was {verdict:?}"),
        )?;
    }
    let shown = |host: &Host| {
        let (_, bytes) = host.stream(block, sample.output.as_str());
        let mut windows = bytes.windows(sample.shows.len().max(1));
        windows.any(|window| window == sample.shows).then_some(())
    };
    bench
        .host
        .until("what was typed showed, in order", shown)
        .await?;
    Ok(())
}

pub(super) async fn takes_a_size_and_goes_on<S: Subject>(bench: &mut Bench<S>) -> Checked {
    let size = need(bench.samples.size, "it has no size")?;
    let (block, _) = bench.block().await?;
    bench.host.resize(block, size);
    let mut nothing = size;
    (nothing.width, nothing.height) = (0, 0);
    bench.host.resize(block, nothing);
    bench.host.settle().await;
    let state = bench.host.run(block).map(|run| run.state);
    ensure(state == Some(RunState::Running), "a size ended it")
}

/// A picture says which chunks are in it. One that is wrong about that shows
/// some output twice, or never.
pub(super) async fn serves_a_picture_of_its_stream<S: Subject>(bench: &mut Bench<S>) -> Checked {
    let (block, _) = bench.block().await?;
    let made_by = bench.host.block(block).map(|block| block.made_by.known);
    let declared = bench.host.declaration(&bench.name);
    let flavor = made_by.and_then(|by| declared?.flavor(&by.flavor).cloned());
    let mut outputs = flavor.into_iter().flat_map(|flavor| flavor.outputs);
    let stream = outputs.find(|output| output.delivery == Delivery::Stream);
    let stream = need(stream, "it has no stream")?;
    bench.host.settle().await;
    let view = |formats| OpenView {
        output: stream.name.clone(),
        formats,
        size: bench.samples.size,
    };
    let cut = worked(bench.host.view(block, view(stream.formats.clone())).await)?;
    ensure(
        stream.formats.contains(&cut.format),
        format!("a picture in {}", cut.format),
    )?;
    let (seq, _) = bench.host.stream(block, stream.name.as_str());
    ensure(
        cut.after == seq,
        format!("the picture says {} and the stream is at {seq}", cut.after),
    )?;
    let odd = worked("no.such.format/9".parse())?;
    let refused = bench.host.view(block, view(vec![odd])).await;
    ensure(refused.is_err(), "it drew in a format it does not have")
}

/// The host is slow to read. The creator waits, and loses nothing.
pub(super) async fn keeps_to_its_credit<S: Subject>(bench: &mut Bench<S>) -> Checked {
    if bench.subject.form() == Form::Linked {
        return Err(Stopped::Skipped(
            "linked creators need no credit".to_owned(),
        ));
    }
    let sample = need(bench.samples.calls.clone(), "it has nothing to call")?;
    let log = need(bench.samples.called_log.clone(), "its calls leave no trace")?;
    bench.host.hold_credit(8 * 1024);
    let (block, _) = bench.block().await?;
    bench.host.settle().await;
    let before = bench.host.log(block, log.as_str()).len();
    let calls: Vec<_> = (0..CALLS)
        .map(|_| {
            let (host, used) = (bench.host.clone(), used(&sample));
            tokio::task::spawn_local(async move {
                let operation = host.operation();
                host.call(block, used, operation).await
            })
        })
        .collect();
    bench.host.settle().await;
    let held = calls.iter().filter(|call| !call.is_finished()).count();
    ensure(held > 0, "it was never held back")?;
    bench.host.give_credit();
    for call in calls {
        worked(worked(call.await)?)?;
    }
    let all = |host: &Host| {
        let grew = host.log(block, log.as_str()).len() - before;
        (grew >= CALLS).then_some(())
    };
    bench.host.until("what was held back arrived", all).await?;
    let gaps = bench.host.gaps(block, log.as_str());
    ensure(gaps.is_empty(), "something was lost while it waited")
}

/// More answers and records than 8 KiB hold, and fewer calls than a
/// connection may queue.
const CALLS: usize = 120;
