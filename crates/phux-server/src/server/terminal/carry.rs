//! A terminal goes on in the next server process: the program and its PTY,
//! what is on the screen and above it, and what is known of the program.

use std::fs::File;
use std::io;
use std::os::fd::IntoRawFd as _;
use std::os::unix::fs::FileExt as _;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use phux_core::block::{BlockKey, Opaque, RunId};
use phux_protocol::v2::terminal::Detail;
use phux_resource::creator::{
    BlockIo as _, BlockPort, Carried, Hold, Refused, Resume, Size, SizeUnit, StartFailed, Started,
    Status,
};
use phux_terminal_api::actor::TerminalHandle;
use phux_terminal_api::handoff::{
    EngineState, ProcessHandoff, StoredEngine, UpgradeHandleRequest, Wants,
};
use phux_terminal_api::{EngineSource, TerminalEngineFactory};
use serde::{Deserialize, Serialize};
use tokio::sync::{RwLock, oneshot};
use tokio_util::sync::CancellationToken;

use super::asks::{Calls, Done};
use super::copies::{Copies, Place};
use super::last::{Last, Saved};
use super::left::{self, Left};
use super::question::Question;
use super::run::{Before, Prompted, Run, Told};
use super::signals::{Sent, Signals};
use super::start::{Reports, launch};
use super::{Terminals, lock, typing};

/// How [`Head`] and what follows it are written: one line of JSON, and then
/// the picture and the rest of an [`EngineState`], one after the other.
const FORMAT: &str = "terminal.carried/1";

/// How long a program may take to read what was typed before.
const READS_WITHIN: Duration = Duration::from_secs(3);

/// How long it may take until what an ended program left is there. An end that
/// may be the system's is told a second later.
const LEAVES_WITHIN: Duration = Duration::from_secs(3);

/// What is carried beside the picture. It can't be printed, for the token.
#[derive(Default, Serialize, Deserialize)]
pub(super) struct Head {
    cols: u16,
    rows: u16,
    #[serde(default)]
    cell: Option<(u16, u16)>,
    child: i32,
    /// The engine, which is in the file of the upgrade.
    #[serde(default)]
    copy: Option<Place>,
    /// How long the engine is that a server without `copy` put in front of the
    /// picture.
    #[serde(default, skip_serializing)]
    whole: usize,
    /// How long the picture is. The rest is what is left.
    #[serde(default)]
    picture: usize,
    #[serde(default)]
    status: Status,
    #[serde(default)]
    detail: Detail,
    #[serde(default)]
    prompted: Prompted,
    #[serde(default)]
    question: Question,
    #[serde(flatten)]
    last: Saved,
    /// What the program signs its reports with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    secret: Option<String>,
    #[serde(default)]
    calls: Vec<Done>,
    #[serde(default)]
    signals: Vec<Sent>,
}

impl Head {
    pub(super) fn of(handoff: &ProcessHandoff, copy: Option<Place>) -> Self {
        Self {
            cols: handoff.cols,
            rows: handoff.rows,
            cell: handoff.cell_px,
            child: handoff.child_pid.unwrap_or_default(),
            copy,
            picture: handoff.scrollback_bytes.len() + handoff.vt_replay_bytes.len(),
            ..Self::default()
        }
    }

    pub(super) fn write(&self, handoff: &ProcessHandoff) -> serde_json::Result<Opaque> {
        let mut bytes = serde_json::to_vec(self)?;
        bytes.push(b'\n');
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
}

/// `file` is the one of the upgrade.
fn read(state: &Opaque, file: &Arc<File>) -> Result<(Head, EngineState), String> {
    if *state.format != *FORMAT {
        return Err(format!("{} is not {FORMAT}", state.format));
    }
    let end = state.bytes.iter().position(|byte| *byte == b'\n');
    let end = end.ok_or("it has no head")?;
    let head: Head = serde_json::from_slice(&state.bytes[..end]).map_err(|why| why.to_string())?;
    let parts = &state.bytes[end + 1..];
    let cut = parts
        .split_at_checked(head.whole)
        .and_then(|(whole, rest)| Some((whole, rest.split_at_checked(head.picture)?)));
    let (whole, (picture, rest)) = cut.ok_or("it is cut short")?;
    let whole = match &head.copy {
        Some(copy) => Some(copy.stored(file)),
        None if whole.is_empty() => None,
        None => Some(in_a_file(whole).map_err(|why| why.to_string())?),
    };
    let state = EngineState {
        whole,
        picture: picture.to_vec(),
        rest: rest.to_vec(),
    };
    Ok((head, state))
}

/// The program that goes on in `state`, if it is of a terminal.
pub(in crate::server) fn child_of(state: &Opaque) -> Option<i32> {
    if *state.format != *FORMAT {
        return None;
    }
    let head = state.bytes.split(|byte| *byte == b'\n').next()?;
    let head: Head = serde_json::from_slice(head).ok()?;
    Some(head.child)
}

/// An engine that did not come in one.
fn in_a_file(whole: &[u8]) -> io::Result<StoredEngine> {
    let file = tempfile::tempfile()?;
    file.write_all_at(whole, 0)?;
    let len = u32::try_from(whole.len()).map_err(io::Error::other)?;
    Ok(StoredEngine {
        file: Arc::new(file),
        at: 0,
        parts: vec![len].into_iter(),
    })
}

/// How terminals are carried, and who may go on while they are. Drawing one
/// with a long history takes the server's thread for a while, and that is no
/// time in which a program could read. So they share it while programs read
/// what was typed, and one at a time has it to be drawn.
pub(super) type Turns = Arc<RwLock<How>>;

/// What a terminal goes on from.
#[derive(Debug, Clone, Default)]
pub(in crate::server) enum How {
    /// What any program can draw.
    #[default]
    Picture,
    /// Its engine, in this file.
    Engine(Arc<Copies>),
}

/// Whether the engine of this program can go on from every terminal in
/// `carried` that it has not tried yet. A long history takes a while to read,
/// so several are read at once.
pub(in crate::server) fn can_go_on(
    carried: &[Opaque],
    file: &Arc<File>,
    engine: &dyn TerminalEngineFactory,
) -> Result<(), String> {
    let reads = |state: &Opaque| {
        if *state.format != *FORMAT {
            return Ok(());
        }
        let (head, state) = read(state, file)?;
        match state.whole {
            Some(whole) if !head.copy.is_some_and(|copy| copy.tried) => {
                engine.reads(whole).map_err(|why| why.to_string())
            }
            _ => Ok(()),
        }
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

/// What is carried of a run.
pub(super) struct Going {
    pub(super) key: (BlockKey, RunId),
    pub(super) typed: typing::Queue,
    pub(super) terminal: TerminalHandle,
    pub(super) question: Arc<Mutex<Question>>,
    pub(super) told: Arc<Mutex<Told>>,
    pub(super) calls: Calls,
    pub(super) signals: Signals,
    /// Cancelled once the program is gone.
    pub(super) over: CancellationToken,
    /// What it left then.
    pub(super) last: Arc<Mutex<Option<Arc<Left>>>>,
}

/// Why a program is not carried.
enum Not {
    /// It ends by itself.
    Ended,
    Refused(Refused),
}

fn refused(why: impl Into<String>) -> Not {
    Not::Refused(Refused::new(why))
}

/// Give the program, or what it left if it ended, also just now.
pub(super) async fn carry(run: Going, turns: Turns) -> Result<Option<Carried>, Refused> {
    let handed = tokio::select! {
        biased;
        () = run.over.cancelled() => Err(Not::Ended),
        handed = hand_over(&run, turns) => handed,
    };
    match handed {
        Ok(carried) => return Ok(Some(carried)),
        Err(Not::Refused(why)) => return Err(why),
        Err(Not::Ended) => {}
    }
    let over = tokio::time::timeout(LEAVES_WITHIN, run.over.cancelled()).await;
    over.map_err(|_| Refused::new("its program just ended"))?;
    let left = lock(&run.last).clone();
    match left {
        Some(left) => left.carry().await,
        None => Ok(None),
    }
}

/// Stop reading what the program says, and give everything there is of it.
async fn hand_over(run: &Going, turns: Turns) -> Result<Carried, Not> {
    let unread = |_| refused("its program does not read what was typed");
    let reads = turns.read().await;
    let signals = tokio::time::timeout(READS_WITHIN, async {
        let signals = run.signals.all().await;
        run.typed.all_written().await;
        signals
    });
    let signals = signals.await.map_err(unread)?;
    drop(reads);
    let turn = turns.write().await;
    let (reply, handed) = oneshot::channel();
    let wants = match &*turn {
        How::Picture => Wants::Picture,
        How::Engine(copies) => Wants::Engine {
            copied: copies.has(run.key),
        },
    };
    let asked = run
        .terminal
        .upgrade
        .send(UpgradeHandleRequest { wants, reply });
    asked.await.map_err(|_| Not::Ended)?;
    let mut handoff = handed.await.map_err(|_| Not::Ended)?;
    let how = turn.clone();
    drop(turn);
    let token = handoff.program_resume_token.take();
    let (Some(master), Some(_)) = (handoff.master_fd.take(), handoff.child_pid) else {
        return Err(Not::Ended);
    };
    let copy = match (how, handoff.engine.take()) {
        (How::Engine(copies), Some(engine)) => {
            let copy = copies.add(run.key, engine).await;
            Some(copy.map_err(|why| refused(why.to_string()))?)
        }
        // As it was copied before, unless it had to be drawn.
        (How::Engine(copies), None) if handoff.vt_replay_bytes.is_empty() => copies.place(run.key),
        _ => None,
    };
    let told = lock(&run.told).clone();
    let head = Head {
        status: told.status,
        detail: told.detail,
        prompted: told.prompted,
        question: lock(&run.question).clone(),
        last: told.last.now().clone(),
        secret: token.map(|token| token.as_str().to_owned()),
        calls: run.calls.all(),
        signals,
        ..Head::of(&handoff, copy)
    };
    let state = head
        .write(&handoff)
        .map_err(|why| refused(why.to_string()))?;
    let hold = handoff.hold;
    Ok(Carried {
        state,
        fds: vec![master],
        hold: Hold::new(move || drop(hold)),
    })
}

impl Terminals {
    /// How each terminal is carried from now on.
    pub(in crate::server) async fn carry_as(&self, how: How) {
        *self.turns.write().await = how;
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
        let file = self.before.upgrade();
        let file = file.ok_or_else(|| failed("there was no upgrade".to_owned()))?;
        let (head, state) = read(state, &file).map_err(failed)?;
        let [master] = <[_; 1]>::try_from(resume.carried.fds)
            .map_err(|fds| failed(format!("{} descriptors came with it", fds.len())))?;
        let source = EngineSource::Adopt {
            master_fd: master.into_raw_fd(),
            child_pid: head.child,
            state,
        };
        let session = Arc::default();
        let start = &resume.start;
        let launch = launch(start.flavor.as_str(), &start.options).ok();
        let kept = self.kept.as_ref().zip(launch);
        let reports = Reports {
            kept: kept.and_then(|(kept, launch)| kept.of(key.0, &launch)),
            token: head.secret,
            clock: head.last.program.as_ref().map(|it| (it.pid, it.time)),
        };
        let engine = self.engine((head.cols, head.rows), source, reports, &session)?;
        let told = Told {
            status: head.status,
            detail: head.detail,
            last: Last::goes_on(Saved::of(resume.start.saved.as_ref()), head.last),
            says: None,
            prompted: head.prompted,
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
                session,
            },
        );
        let run = run.map_err(failed)?;
        run.still();
        if head.cell.is_some() {
            let size = Size {
                width: head.cols.into(),
                height: head.rows.into(),
                unit: SizeUnit::Cells,
                cell: head.cell,
                scale: None,
            };
            if let Err(why) = run.resize(size) {
                tracing::warn!(%why, "a terminal that goes on does not take its size");
            }
        }
        lock(&self.runs).insert(key, run.clone());
        Ok(Run::started(&run))
    }
}

/// What sets a title that the engine is to have again.
fn osc_title_sequence(title: &str) -> Vec<u8> {
    let clean: String = title.chars().filter(|c| !c.is_control()).collect();
    format!("\x1b]2;{clean}\x1b\\").into_bytes()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use phux_core::block::Opaque;

    use super::{FORMAT, child_of, read};

    type Tested = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn a_title_loses_its_control_characters() {
        let title = super::osc_title_sequence("a\x07b\x1b]0;c");
        assert_eq!(title, b"\x1b]2;ab]0;c\x1b\\");
    }

    #[test]
    fn a_picture_may_have_any_bytes() -> Tested {
        let head = r#"{"cols":80,"rows":24,"child":7,"whole":1,"picture":2,"later":true}"#;
        let state = |format: &str, bytes: Vec<u8>| Opaque {
            format: format.into(),
            bytes: bytes.into(),
        };
        let whole = [head.as_bytes(), b"\na\n\xff\x1b["].concat();
        let file = Arc::new(tempfile::tempfile()?);
        let read = |state: &Opaque| read(state, &file);
        let (read_head, read_state) = read(&state(FORMAT, whole.clone()))?;
        assert_eq!((read_head.cols, read_head.child), (80, 7));
        assert_eq!(child_of(&state(FORMAT, whole.clone())), Some(7));
        assert_eq!(child_of(&state("acme.carried/1", whole.clone())), None);
        let mut engine = read_state.whole.ok_or("no engine")?;
        assert_eq!(engine.part()?, Some(b"a".to_vec()));
        assert_eq!(engine.part()?, None);
        assert_eq!(read_state.picture, b"\n\xff");
        assert_eq!(read_state.rest, b"\x1b[");
        assert!(read(&state(FORMAT, whole[..whole.len() - 3].to_vec())).is_err());
        assert!(read(&state("acme.carried/1", whole)).is_err());
        assert!(read(&state(FORMAT, head.into())).is_err());
        Ok(())
    }
}
