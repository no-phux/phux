//! Questions.

use phux_core::block::BlockKey;
use phux_resource::creator::{AnswerVerdict, Ask, Reply};

use super::Stopped;
use super::bench::{Bench, Checked, ensure, need, worked};
use super::rig::Rig;
use crate::core::{Core, Restart};
use crate::host::owner;
use crate::subject::Subject;

/// Make it ask, and get the question.
async fn asked<S: Subject, C: Core>(
    bench: &Bench<S, C>,
    block: BlockKey,
) -> Result<(Ask, Reply), Stopped> {
    let (sample, reply) = need(bench.samples.asks.clone(), "it asks nothing")?;
    worked(bench.call(block, &sample, None).await)?;
    let open = |host: &Rig<C>| host.asks(block).into_iter().next();
    let ask = bench.host.until("it asked", open).await?;
    Ok((ask, reply))
}

/// The first answer wins, whoever else was answering.
pub(super) async fn takes_one_answer_and_no_second<S: Subject, C: Core>(
    bench: &Bench<S, C>,
) -> Checked {
    need(bench.samples.asks.as_ref(), "it asks nothing")?;
    let at = bench.block().await?;
    let (block, _) = at;
    let (ask, reply) = asked(bench, block).await?;
    let mut old = bench.host.reply_to(&ask, reply.clone(), owner());
    old.revision += 1;
    let verdict = bench.host.tap.answer(at, &old).await;
    ensure(
        !matches!(verdict, AnswerVerdict::Taken | AnswerVerdict::Unknown),
        format!("an answer to another revision was {verdict:?}"),
    )?;
    // Core checks for a person. Whether it is one of its own, only the
    // creator can say.
    if let Some(stranger) = bench.samples.stranger.clone() {
        let theirs = bench.host.reply_to(&ask, reply.clone(), stranger);
        let verdict = bench.host.tap.answer(at, &theirs).await;
        ensure(
            matches!(verdict, AnswerVerdict::Refused { .. }),
            format!("a stranger's answer was {verdict:?}"),
        )?;
        ensure(
            bench.host.asks(block).contains(&ask),
            "a stranger closed the question",
        )?;
    }
    let first = bench.host.reply_to(&ask, reply.clone(), owner());
    let verdict = bench.host.core.answer(block, first.clone()).await;
    ensure(
        verdict == AnswerVerdict::Taken,
        format!("it was {verdict:?}"),
    )?;
    let closed = |host: &Rig<C>| host.asks(block).is_empty().then_some(());
    bench.host.until("the question closed", closed).await?;
    let again = bench.host.tap.answer(at, &first).await;
    ensure(
        again == AnswerVerdict::Taken,
        format!("the same answer again was {again:?}"),
    )?;
    let second = bench.host.reply_to(&ask, reply, owner());
    let verdict = bench.host.tap.answer(at, &second).await;
    ensure(
        verdict == AnswerVerdict::TooLate,
        format!("a second answer was {verdict:?}"),
    )
}

/// Core stores no question, so the creator is where it survives.
pub(super) async fn asks_again_after_it_comes_back<S: Subject, C: Core>(
    bench: &Bench<S, C>,
) -> Checked {
    need(bench.samples.asks.as_ref(), "it asks nothing")?;
    need(
        bench.samples.comes_back.then_some(()),
        "it holds nothing once cut off",
    )?;
    let (block, _) = bench.block().await?;
    let (ask, reply) = asked(bench, block).await?;
    bench.subject.hand_over().await;
    bench.cut();
    worked(bench.host.core.restart(Restart::Cold).await)?;
    ensure(
        bench.host.asks(block).is_empty(),
        "the host kept a question",
    )?;
    bench.connect().await?;
    let same = |host: &Rig<C>| host.asks(block).contains(&ask).then_some(());
    bench
        .host
        .until("the same question came back", same)
        .await?;
    let answer = bench.host.reply_to(&ask, reply, owner());
    let verdict = bench.host.core.answer(block, answer).await;
    ensure(
        verdict == AnswerVerdict::Taken,
        format!("it was {verdict:?}"),
    )
}
