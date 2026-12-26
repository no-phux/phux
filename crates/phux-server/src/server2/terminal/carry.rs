//! A terminal goes on in the next server process: the program and its PTY,
//! what is on the screen and above it, and what is known of the program.

use std::os::fd::IntoRawFd as _;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use phux_core::block::{BlockKey, Opaque, RunId};
use phux_protocol::v2::terminal::Detail;
use phux_resource::creator::{
    BlockIo as _, BlockPort, Carried, Hold, Refused, Resume, Size, SizeUnit, StartFailed, Started,
    Status,
};
use phux_terminal_api::actor::TerminalHandle;
use phux_terminal_api::handoff::{EngineState, ProcessHandoff, UpgradeHandleRequest, Wants};
use phux_terminal_api::{EngineSource, TerminalEngineFactory};
use serde::{Deserialize, Serialize};
use tokio::sync::{RwLock, oneshot};

use super::asks::{Calls, Done};
use super::last::Last;
use super::left::{self, Left};
use super::question::Question;
use super::run::{Before, Run, Told};
use super::signals::{Sent, Signals};
use super::{Terminals, lock, typing};
use crate::runtime::upgrade::kinds::terminal::osc_title_sequence;

/// How [`Head`] and what follows it are written: one line of JSON, and then
/// the three parts of an [`EngineState`], one after the other.
const FORMAT: &str = "terminal.carried/1";

/// How long a program may take to read what was typed before.
const READS_WITHIN: Duration = Duration::from_secs(3);

/// What is carried beside the picture.
#[derive(Debug, Serialize, Deserialize)]
struct Head {
    cols: u16,
    rows: u16,
    #[serde(default)]
    cell: Option<(u16, u16)>,
    child: i32,
    /// How long the first two parts are. The third is what is left.
    #[serde(default)]
    whole: usize,
    #[serde(default)]
    picture: usize,
    #[serde(default)]
    status: Status,
    #[serde(default)]
    detail: Detail,
    #[serde(default)]
    question: Question,
    #[serde(default)]
    directory: Option<String>,
    #[serde(default)]
    calls: Vec<Done>,
    #[serde(default)]
    signals: Vec<Sent>,
}

fn write(head: &Head, handoff: &ProcessHandoff) -> serde_json::Result<Opaque> {
    let mut bytes = serde_json::to_vec(head)?;
    bytes.push(b'\n');
    bytes.extend_from_slice(&handoff.engine);
    bytes.extend_from_slice(&handoff.scrollback_bytes);
    bytes.extend_from_slice(&handoff.vt_replay_bytes);
    bytes.extend_from_slice(&handoff.program_status);
    if let Some(title) = &handoff.osc_title {
        bytes.extend_from_slice(&osc_title_sequence(title));
    }
    // Its rest is what the program writes next.
    bytes.extend_from_slice(&handoff.unfinished);
    Ok(Opaque {
        format: FORMAT.into(),
        bytes: bytes.into(),
    })
}

fn read(state: &Opaque) -> Result<(Head, EngineState), String> {
    if *state.format != *FORMAT {
        return Err(format!("{} is not {FORMAT}", state.format));
    }
    let end = state.bytes.iter().position(|byte| *byte == b'\n');
    let end = end.ok_or("it has no head")?;
    let head: Head = serde_json::from_slice(&state.bytes[..end]).map_err(|why| why.to_string())?;
    let parts = &state.bytes[end + 1..];
    let cut = parts
        .split_at_checked(head.whole)
        .and_then(|(whole, rest)| {
            let (picture, rest) = rest.split_at_checked(head.picture)?;
            Some(EngineState {
                whole: whole.to_vec(),
                picture: picture.to_vec(),
                rest: rest.to_vec(),
            })
        });
    Ok((head, cut.ok_or("it is cut short")?))
}

/// Who may go on while terminals are carried. Drawing one with a long history
/// takes the server's thread for a while, and that is no time in which a
/// program could read. So they share it while programs read what was typed,
/// and one at a time has it to be drawn.
pub(super) type Turns = Arc<RwLock<Wants>>;

/// Whether the engine of this program can go on from every terminal in
/// `carried`. A long history takes a while to read, so several are read at once.
pub(in crate::server2) fn can_go_on(
    carried: &[Opaque],
    engine: &dyn TerminalEngineFactory,
) -> Result<(), String> {
    let reads = |state: &Opaque| {
        if *state.format != *FORMAT {
            return Ok(());
        }
        let (_, state) = read(state)?;
        if state.whole.is_empty() {
            return Ok(());
        }
        engine.reads(&state.whole).map_err(|why| why.to_string())
    };
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let share = carried.len().div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        let parts = carried.chunks(share);
        let parts = parts.map(|part| scope.spawn(move || part.iter().try_for_each(reads)));
        let parts: Vec<_> = parts.collect();
        let failed = |_| Err("the engine failed".to_owned());
        (parts.into_iter()).try_for_each(|part| part.join().unwrap_or_else(failed))
    })
}

/// Stop reading what the program says, and give everything there is of it.
pub(super) async fn carry(
    turns: Turns,
    typed: typing::Queue,
    terminal: TerminalHandle,
    question: Arc<Mutex<Question>>,
    told: Arc<Mutex<Told>>,
    calls: Calls,
    signals: Signals,
) -> Result<Option<Carried>, Refused> {
    let gone = || Refused::new("its program just ended");
    let unread = |_| Refused::new("its program does not read what was typed");
    let reads = turns.read().await;
    let signals = tokio::time::timeout(READS_WITHIN, async {
        let signals = signals.all().await;
        typed.all_written().await;
        signals
    });
    let signals = signals.await.map_err(unread)?;
    drop(reads);
    let turn = turns.write().await;
    let (reply, handed) = oneshot::channel();
    let wants = *turn;
    let asked = terminal.upgrade.send(UpgradeHandleRequest { wants, reply });
    asked.await.map_err(|_| gone())?;
    let mut handoff = handed.await.map_err(|_| gone())?;
    drop(turn);
    let (Some(master), Some(child)) = (handoff.master_fd.take(), handoff.child_pid) else {
        return Err(gone());
    };
    let told = lock(&told).clone();
    let head = Head {
        cols: handoff.cols,
        rows: handoff.rows,
        cell: handoff.cell_px,
        child,
        whole: handoff.engine.len(),
        picture: handoff.scrollback_bytes.len() + handoff.vt_replay_bytes.len(),
        status: told.status,
        detail: told.detail,
        question: lock(&question).clone(),
        directory: told.last.directory(),
        calls: calls.all(),
        signals,
    };
    let state = write(&head, &handoff).map_err(|why| Refused::new(why.to_string()))?;
    let hold = handoff.hold;
    Ok(Some(Carried {
        state,
        fds: vec![master],
        hold: Hold::new(move || drop(hold)),
    }))
}

impl Terminals {
    /// What the next server process wants of each terminal.
    pub(in crate::server2) async fn carry_as(&self, wants: Wants) {
        *self.turns.write().await = wants;
    }

    /// Go on with what [`carry`] gave in the process before.
    pub(super) fn go_on(
        &self,
        key: (BlockKey, RunId),
        resume: Resume,
        port: BlockPort,
    ) -> Result<Started, StartFailed> {
        let failed = |why: String| StartFailed {
            stage: "resume".to_owned(),
            errno: None,
            why,
        };
        let state = &resume.carried.state;
        if *state.format == *left::FORMAT {
            return Left::read(state).map_err(failed);
        }
        let (head, state) = read(state).map_err(failed)?;
        let [master] = <[_; 1]>::try_from(resume.carried.fds)
            .map_err(|fds| failed(format!("{} descriptors came with it", fds.len())))?;
        let source = EngineSource::Adopt {
            master_fd: master.into_raw_fd(),
            child_pid: head.child,
            state,
        };
        let engine = self.engine(head.cols, head.rows, source)?;
        let told = Told {
            status: head.status,
            detail: head.detail,
            last: Last::goes_on(resume.start.saved.as_ref(), head.directory),
        };
        let question = head.question.goes_on();
        let run = Run::begin(
            self,
            key,
            engine,
            port,
            Before {
                told,
                question,
                calls: Calls::of(head.calls),
                signals: Signals::of(head.signals),
            },
        );
        let run = run.map_err(failed)?;
        if head.cell.is_some() {
            let size = Size {
                width: head.cols.into(),
                height: head.rows.into(),
                unit: SizeUnit::Cells,
                cell: head.cell,
            };
            if let Err(why) = run.resize(size) {
                tracing::warn!(%why, "a terminal that goes on does not take its size");
            }
        }
        lock(&self.runs).insert(key, run.clone());
        Ok(Run::started(&run))
    }
}

#[cfg(test)]
mod tests {
    use phux_core::block::Opaque;

    use super::{FORMAT, read};

    type Tested = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn a_picture_may_have_any_bytes() -> Tested {
        let head = r#"{"cols":80,"rows":24,"child":7,"whole":1,"picture":2,"later":true}"#;
        let state = |format: &str, bytes: Vec<u8>| Opaque {
            format: format.into(),
            bytes: bytes.into(),
        };
        let whole = [head.as_bytes(), b"\na\n\xff\x1b["].concat();
        let (read_head, read_state) = read(&state(FORMAT, whole.clone()))?;
        assert_eq!((read_head.cols, read_head.child), (80, 7));
        assert_eq!(read_state.whole, b"a");
        assert_eq!(read_state.picture, b"\n\xff");
        assert_eq!(read_state.rest, b"\x1b[");
        assert!(read(&state(FORMAT, whole[..whole.len() - 3].to_vec())).is_err());
        assert!(read(&state("acme.carried/1", whole)).is_err());
        assert!(read(&state(FORMAT, head.into())).is_err());
        Ok(())
    }
}
