//! A program that goes on while its engine is replaced.

use std::os::fd::IntoRawFd as _;
use std::os::unix::fs::FileExt as _;
use std::sync::Arc;
use std::time::Duration;

use phux_config_core::limits::ScrollbackLimits;
use phux_terminal_api::actor::{ScreenReply, ScreenRequest};
use phux_terminal_api::handoff::{
    EngineCopy, EngineState, ProcessHandoff, StoredEngine, TakeBack, Wants,
};

use super::*;
use crate::TerminalActorBundle;
use crate::actor::actor_types::PtySource;

type Tested<T = ()> = Result<T, Box<dyn std::error::Error>>;

const PATIENCE: Duration = Duration::from_secs(30);
/// A history that keeps every line.
const WHOLE: ScrollbackLimits = ScrollbackLimits::new(100_000, u32::MAX);

const ENGINE: Wants = Wants::Engine { copied: false };

/// A shell that runs `script`.
fn run(script: &str) -> Tested<(ResourceHandle, CancellationToken)> {
    let mut command = portable_pty::CommandBuilder::new("sh");
    command.args(["-c", script]);
    let bundle = TerminalActor::build(
        80,
        24,
        PtySource::Spawn(command),
        WHOLE,
        CancellationToken::new(),
        None,
        HangupPolicy::default(),
    );
    Ok(start(bundle?))
}

fn start(bundle: TerminalActorBundle) -> (ResourceHandle, CancellationToken) {
    let (handle, token) = (bundle.handle, bundle.token);
    tokio::task::spawn_local(bundle.actor.run());
    (handle, token)
}

pub(in crate::actor) fn stored(copy: &EngineCopy) -> Tested<StoredEngine> {
    let file = tempfile::tempfile()?;
    file.write_all_at(&copy.bytes, 0)?;
    Ok(StoredEngine {
        file: Arc::new(file),
        at: 0,
        parts: copy.parts.clone().into_iter(),
    })
}

/// The next engine, as the next server process makes it.
fn take_over(handoff: ProcessHandoff) -> Tested<(ResourceHandle, CancellationToken)> {
    let state = EngineState {
        whole: handoff.engine.as_ref().map(stored).transpose()?,
        picture: [handoff.scrollback_bytes, handoff.vt_replay_bytes].concat(),
        rest: [handoff.program_status, handoff.unfinished].concat(),
    };
    let bundle = TerminalActor::new_with_adopted_pty(
        handoff.master_fd.ok_or("no master")?.into_raw_fd(),
        handoff.child_pid.ok_or("no child")?,
        handoff.cols,
        handoff.rows,
        WHOLE,
        CancellationToken::new(),
        &state,
    );
    Ok(start(bundle?))
}

/// Every line it has.
async fn lines(handle: &ResourceHandle) -> Tested<Vec<String>> {
    let (reply, answer) = oneshot::channel();
    let asked = ScreenRequest {
        pane: 0,
        scrollback: Some(0),
        cells: false,
        format: 0,
        reply,
    };
    let terminal = handle.terminal()?;
    terminal.screen.send(asked).await?;
    let ScreenReply::Projection(screen) = answer.await? else {
        return Err("no projection".into());
    };
    let history = screen.scrollback.into_iter();
    Ok(history
        .chain(screen.lines)
        .map(|line| line.trim_end().to_owned())
        .filter(|line| !line.is_empty())
        .collect())
}

async fn until(handle: &ResourceHandle, done: impl Fn(&[String]) -> bool) -> Tested<Vec<String>> {
    let look = async {
        loop {
            let lines = lines(handle).await?;
            if done(&lines) {
                return Ok(lines);
            }
            tokio::task::yield_now().await;
        }
    };
    tokio::time::timeout(PATIENCE, look).await?
}

/// Ten engines, one after the other, and every line once and in order.
#[tokio::test(flavor = "current_thread")]
async fn nothing_a_program_writes_is_lost_between_two_engines() -> Tested {
    const LAST: usize = 40_000;
    on_local!(async {
        let count = format!("i=0; while [ $i -lt {LAST} ]; do i=$((i+1)); echo $i; done; read x");
        let (mut handle, mut token) = run(&count)?;
        let mut held = Vec::new();
        for turn in 1..=10 {
            until(&handle, |lines| lines.len() > turn * 100).await?;
            let mut handoff = request_upgrade(&handle, ENGINE).await;
            held.push(std::mem::replace(&mut handoff.hold, TakeBack::new().0));
            (handle, token) = take_over(handoff)?;
        }
        let last = LAST.to_string();
        let lines = until(&handle, |lines| lines.last() == Some(&last)).await?;
        let all: Vec<_> = (1..=LAST).map(|n| n.to_string()).collect();
        let first_wrong = lines.iter().zip(&all).find(|(line, n)| line != n);
        assert_eq!(first_wrong, None);
        assert_eq!(lines.len(), LAST);
        assert_eq!(held.len(), 10, "none of them read again");
        token.cancel();
        Ok(())
    })
    .await
}

/// The next engine shows the same, and what a sequence was cut in is the same
/// sequence there, whether it goes on from the engine or from a picture.
#[tokio::test(flavor = "current_thread")]
async fn a_sequence_that_was_cut_goes_on() -> Tested {
    on_local!(async {
        for wants in [ENGINE, Wants::Picture] {
            let (handle, _token) =
                run(r"stty -echo; printf 'old\na\033[3'; read x; printf '1mred\n'; read x")?;
            until(&handle, |lines| lines == ["old", "a"]).await?;
            // Whoever attaches now gets the start of the sequence, too.
            let (reply, picture) = oneshot::channel();
            let terminal = handle.terminal()?;
            terminal.snapshot.send(whole_snapshot(reply)).await?;
            assert!(picture.await??.0.bytes.ends_with(b"\x1b[3"));

            let mut handoff = request_upgrade(&handle, wants).await;
            assert_eq!(handoff.engine.is_none(), wants == Wants::Picture);
            assert_eq!(handoff.vt_replay_bytes.is_empty(), wants == ENGINE);
            assert_eq!(handoff.unfinished, b"\x1b[3");
            let _held = std::mem::replace(&mut handoff.hold, TakeBack::new().0);
            let (next, token) = take_over(handoff)?;
            until(&next, |lines| lines == ["old", "a"]).await?;
            type_in(&next, b"\n").await?;
            until(&next, |lines| lines == ["old", "ared"]).await?;
            token.cancel();
        }
        Ok(())
    })
    .await
}

/// Nothing is lost for the old engine either, when nobody takes the program.
#[tokio::test(flavor = "current_thread")]
async fn a_program_that_nobody_takes_goes_on_where_it_was() -> Tested {
    on_local!(async {
        let count = "i=0; while [ $i -lt 20000 ]; do i=$((i+1)); echo $i; done; read x";
        let (handle, token) = run(count)?;
        for turn in 1..=5 {
            until(&handle, |lines| lines.len() > turn * 100).await?;
            drop(request_upgrade(&handle, ENGINE).await);
        }
        let lines = until(&handle, |lines| lines.last().is_some_and(|n| n == "20000")).await?;
        assert_eq!(lines.len(), 20_000);
        token.cancel();
        Ok(())
    })
    .await
}

/// It is refused while the program still has its engine, and never becomes an
/// empty terminal.
#[tokio::test(flavor = "current_thread")]
async fn an_engine_that_is_damaged_is_not_gone_on_from() -> Tested {
    use phux_terminal_api::TerminalEngineFactory as _;

    on_local!(async {
        let (handle, token) = run("echo up; sleep 1000")?;
        until(&handle, |lines| !lines.is_empty()).await?;
        let mut handoff = request_upgrade(&handle, ENGINE).await;
        assert!(
            handoff.vt_replay_bytes.is_empty(),
            "it is not drawn as well"
        );
        let mut copy = handoff.engine.take().ok_or("no engine")?;
        crate::TerminalEngine.reads(stored(&copy)?)?;
        let mut bytes = copy.bytes.to_vec();
        bytes[copy.parts[0] as usize / 2] ^= 0xff;
        copy.bytes = bytes.into();
        assert!(crate::TerminalEngine.reads(stored(&copy)?).is_err());
        handoff.engine = Some(copy);
        let _hold = std::mem::replace(&mut handoff.hold, TakeBack::new().0);
        assert!(take_over(handoff).is_err());
        token.cancel();
        Ok(())
    })
    .await
}

/// A long history is there as soon as somebody looks, in order with what the
/// program wrote meanwhile, and nothing is written twice for it.
#[tokio::test(flavor = "current_thread")]
async fn a_long_history_comes_after_what_is_seen() -> Tested {
    const LAST: usize = 9_000;
    on_local!(async {
        let count = "i=0; while [ $i -lt 9000 ]; do i=$((i+1)); echo $i; done; \
            read x; echo more; read x";
        let (handle, _token) = run(count)?;
        let last = LAST.to_string();
        until(&handle, |lines| lines.last() == Some(&last)).await?;

        let copy = request_upgrade(&handle, Wants::Copy { copied: false }).await;
        let copy = copy.engine.ok_or("no copy")?;
        assert!(copy.parts.len() > 3, "{:?}", copy.parts);
        let copied = Wants::Engine { copied: true };
        let mut handoff = request_upgrade(&handle, copied).await;
        assert!(handoff.engine.is_none(), "nothing changed since the copy");
        assert!(handoff.vt_replay_bytes.is_empty());
        let _held = std::mem::replace(&mut handoff.hold, TakeBack::new().0);
        handoff.engine = Some(copy);

        // Another upgrade comes before the history is read.
        let (between, _token) = take_over(handoff)?;
        let mut handoff = request_upgrade(&between, ENGINE).await;
        let _held = std::mem::replace(&mut handoff.hold, TakeBack::new().0);
        let (next, token) = take_over(handoff)?;
        type_in(&next, b"\n").await?;
        let lines = until(&next, |lines| lines.iter().any(|line| line == "more")).await?;
        let all = (1..=LAST).map(|n| n.to_string());
        let all: Vec<_> = all.chain(["more".to_owned()]).collect();
        assert_eq!(lines, all);

        let changed = request_upgrade(&next, copied).await;
        assert!(changed.engine.is_some(), "it is not as it was copied");
        token.cancel();
        Ok(())
    })
    .await
}

/// One that reads nothing can't be handed over, or what was typed would be
/// lost. It goes on all the same.
#[tokio::test(flavor = "current_thread")]
async fn what_was_typed_and_not_read_is_never_left_behind() -> Tested {
    on_local!(async {
        let (handle, token) = run("stty raw -echo; echo up; sleep 1000")?;
        until(&handle, |lines| !lines.is_empty()).await?;
        type_in(&handle, &vec![b'x'; 512 * 1024]).await?;
        let (reply, mut answer) = oneshot::channel();
        let terminal = handle.terminal()?;
        let asked = UpgradeHandleRequest {
            wants: ENGINE,
            reply,
        };
        terminal.upgrade.send(asked).await?;
        let waited = tokio::time::timeout(Duration::from_millis(300), &mut answer).await;
        assert!(waited.is_err(), "handed over with input in the queue");
        drop(answer);
        // The engine takes it back as soon as nobody waits.
        until(&handle, |lines| lines == ["up"]).await?;
        token.cancel();
        Ok(())
    })
    .await
}

async fn type_in(handle: &ResourceHandle, bytes: &[u8]) -> Tested {
    let terminal = handle.terminal()?;
    let input = &terminal.ordered_input;
    let credit = input.credits().take().await;
    let request = EncodedInputRequest::legacy(bytes.to_vec()).with_credit(credit);
    input.submit(request).map_err(|_| "not typed")?;
    Ok(())
}
