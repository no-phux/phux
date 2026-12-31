//! Conversations that a program beside phux reads.
//!
//! For an agent without a server of its own, a plugin has a program that knows
//! where the agent keeps what was said. It runs while someone looks, and is
//! spoken with as the client of an agent ([`Speaks`]).
//!
//! Nothing that it writes is trusted: a line has a limit, so has what is read
//! in a second, and all of it goes through the [`Picture`](crate::picture) as
//! if an agent had said it. When it ends or writes what nobody understands, the
//! talk is over. It is not started again before someone looks again.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;
use std::{fmt, io};

use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;
use phux_protocol::v2::talk::{Phase, State};
use phux_resource::creator::{AnswerVerdict, CallFailed};
use phux_resource::cwd_query::process_cwd;
use phux_resource::proc_query::{group_members, process_env, process_start_time};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout};
use tokio::sync::watch;
use tokio::time::{Instant, sleep_until};

use crate::acp::{Heard, Speaks};
use crate::service::NoService;
use crate::talk::{Far, News, Work};

/// Most bytes of one line. A whole picture takes half of it.
const MAX_LINE_BYTES: usize = 1024 * 1024;

/// How much is read of a program in a second. The rest waits, and so does the
/// program: all talks are on one thread.
const MAX_BYTES_A_SECOND: usize = 8 * 1024 * 1024;

/// How long it may say nothing while phux waits for what there is.
const ANSWERS_WITHIN: Duration = Duration::from_secs(10);

/// How long it may take to say what there is.
const LOADS_WITHIN: Duration = Duration::from_secs(60);

/// It loads no more often. All who look get all of it each time.
const LOADS_EVERY: Duration = Duration::from_secs(1);

/// How long it may leave a line unread.
const LISTENS_WITHIN: Duration = Duration::from_secs(2);

/// What changes within this time is told at once.
const JOINED_FOR: Duration = Duration::from_millis(40);

/// Most bytes of a variable that it gets.
const MAX_ENV_BYTES: usize = 4096;

/// How such a program is started.
type Starts = Arc<dyn Fn() -> io::Result<Command> + Send + Sync>;

/// A program that reads the conversations of one agent.
#[derive(Clone)]
pub struct Reader {
    /// The agent.
    pub provider: String,
    /// The variables of the agent that it gets.
    pub env: Vec<String>,
    /// Makes the command. Its input and output are set here.
    pub starts: Starts,
    /// Closed when it may run no longer.
    pub allowed: watch::Receiver<()>,
}

impl fmt::Debug for Reader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Reader({})", self.provider)
    }
}

/// One, for the conversations of one process.
#[derive(Debug, Clone)]
pub struct Program {
    reader: Reader,
    /// The agent, and when that started: its number is given to another
    /// process some day.
    agent: (i32, Option<u64>),
    /// Where the agent runs.
    cwd: PathBuf,
    env: Vec<(String, String)>,
}

impl PartialEq for Program {
    fn eq(&self, other: &Self) -> bool {
        self.agent == other.agent && self.reader.allowed.same_channel(&other.reader.allowed)
    }
}

impl Program {
    /// The one that `reader` is for the agent `pid`, which has to be in the
    /// process group `leader` of its terminal: that is in front there.
    ///
    /// This reads the table of processes and blocks meanwhile.
    ///
    /// # Errors
    ///
    /// [`NoService::NoApi`] when nobody said which process the agent is, and
    /// [`NoService::NotInFront`] when that is not in front.
    pub fn of(reader: Reader, leader: i32, pid: Option<i32>) -> Result<Self, NoService> {
        let pid = pid.ok_or(NoService::NoApi)?;
        if !group_members(leader).contains(&pid) {
            return Err(NoService::NotInFront);
        }
        let names: Vec<_> = reader.env.iter().map(String::as_str).collect();
        let env = process_env(pid, &names).ok_or(NoService::NotInFront)?;
        let env = env.into_iter().filter(|(_, is)| is.len() <= MAX_ENV_BYTES);
        Ok(Self {
            agent: (pid, process_start_time(pid)),
            cwd: u32::try_from(pid)
                .ok()
                .and_then(process_cwd)
                .ok_or(NoService::NotInFront)?,
            env: env.collect(),
            reader,
        })
    }
}

/// Why it is over, for a person.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Over {
    pub(crate) why: &'static str,
    /// What the program said about it. That could have something of the
    /// conversation in it, so it goes into no log.
    pub(crate) says: Option<String>,
}

impl From<&'static str> for Over {
    fn from(why: &'static str) -> Self {
        Self { why, says: None }
    }
}

const CANT_START: &str = "the program that reads this conversation can't be started";
const TOO_SLOW: &str = "the program that reads this conversation does not answer";
const ENDED: &str = "the program that reads this conversation ended; open it again to retry";
const TOO_LONG: &str = "the program that reads this conversation says too much at once";
/// Why a conversation ends whose [`Reader`] may run no longer.
pub const TURNED_OFF: &str = "the plugin that reads this conversation was turned off";

/// Have `program` read `session` until nobody wants it or it is over.
pub(crate) async fn talk(program: Program, session: String, far: Far) {
    let mut talking = Talking {
        far,
        speaks: Speaks::new(session, &program.cwd),
        is_told: false,
    };
    let Err(over) = talking.goes_on(&program).await else {
        return;
    };
    let Over { why, says } = over;
    tracing::info!(provider = program.reader.provider, why, "a talk is over");
    let picture = &mut talking.speaks.picture;
    picture.set_state(State {
        phase: Phase::Refused,
        why: Some(says.unwrap_or_else(|| why.to_owned())),
        ..picture.state().clone()
    });
    // There may be more to say than goes into one of them.
    while talking.has_news() {
        let news = talking.news();
        if talking.far.news.send(news).await.is_err() {
            return;
        }
    }
}

struct Talking {
    far: Far,
    speaks: Speaks,
    /// They have a picture that changes can be told of.
    is_told: bool,
}

impl Talking {
    /// Ends well when nobody wants it any more.
    async fn goes_on(&mut self, program: &Program) -> Result<(), Over> {
        let mut runs = Runs::start(program).map_err(|_| CANT_START)?;
        runs.says(&Speaks::begins()).await?;
        let mut allowed = program.reader.allowed.clone();
        let mut asked_at = Instant::now();
        let mut heard_at = asked_at;
        let mut tells_at = asked_at;
        let mut loads_at = None;
        // The first time it loads at once.
        let mut may_load_at = asked_at;
        loop {
            let is_known = self.speaks.is_loaded();
            let has_news = is_known && self.has_news();
            let is_due = tells_at <= Instant::now();
            let answers_by = (heard_at + ANSWERS_WITHIN).min(asked_at + LOADS_WITHIN);
            tokio::select! {
                biased;
                work = self.far.works.recv() => match work {
                    Some(work) => refuse(work),
                    None => return Ok(()),
                },
                // Nothing is ever sent there.
                _ = allowed.changed() => return Err(TURNED_OFF.into()),
                room = self.far.news.clone().reserve_owned(), if has_news && is_due => {
                    let Ok(room) = room else {
                        return Ok(());
                    };
                    room.send(self.news());
                    tells_at = Instant::now() + JOINED_FOR;
                }
                () = sleep_until(tells_at), if has_news && !is_due => {}
                () = sleep_until(answers_by), if !is_known => return Err(TOO_SLOW.into()),
                () = sleep_until(loads_at.unwrap_or(asked_at)), if loads_at.is_some() => {
                    loads_at = None;
                    asked_at = Instant::now();
                    heard_at = asked_at;
                    may_load_at = asked_at + LOADS_EVERY;
                    self.is_told = false;
                    runs.says(&self.speaks.loads()).await?;
                }
                line = runs.lines.next() => {
                    heard_at = Instant::now();
                    match self.speaks.hears(&line?)? {
                        Heard::Nothing => {}
                        Heard::Answer(line) => runs.says(&line).await?,
                        Heard::Load => loads_at = Some(may_load_at),
                    }
                }
            }
        }
    }

    fn has_news(&self) -> bool {
        !self.is_told || self.speaks.picture.has_news()
    }

    fn news(&mut self) -> News {
        if std::mem::replace(&mut self.is_told, true) {
            News::Changes(self.speaks.picture.changes())
        } else {
            News::Cut(self.speaks.picture.cut())
        }
    }
}

/// It only reads. The server says so before it asks.
fn refuse(work: Work) {
    let no = || CallFailed::Refused {
        why: "phux only reads this conversation: use the terminal".to_owned(),
    };
    match work {
        Work::Tell { done, .. } => drop(done.send(Err(no()))),
        Work::Stop { done } => drop(done.send(Err(no()))),
        Work::Answer { done, .. } => drop(done.send(AnswerVerdict::TooLate)),
    }
}

/// The program while it runs. With this it ends, and all that it started in
/// its group.
struct Runs {
    /// It goes first: once the child is waited for, its number may be another
    /// one's.
    _group: Group,
    _child: Child,
    /// The program hears by its end that nobody wants it any more.
    input: ChildStdin,
    lines: Lines,
}

struct Group(Pid);

impl Drop for Group {
    fn drop(&mut self) {
        // It has nothing to lose: it only reads.
        if let Err(why) = killpg(self.0, Signal::SIGKILL) {
            tracing::debug!(%why, "a program that reads was gone");
        }
    }
}

impl Runs {
    fn start(program: &Program) -> io::Result<Self> {
        let mut command = tokio::process::Command::from((program.reader.starts)()?);
        let mut child = command
            .envs(program.env.iter().map(|(name, is)| (name, is)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            // It could have the conversation in it.
            .stderr(Stdio::null())
            .process_group(0)
            .kill_on_drop(true)
            .spawn()?;
        let pid = child.id().and_then(|pid| i32::try_from(pid).ok());
        let pid = pid.ok_or(io::ErrorKind::NotFound)?;
        let group = Group(Pid::from_raw(pid));
        let input = child.stdin.take().ok_or(io::ErrorKind::BrokenPipe)?;
        let output = child.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?;
        Ok(Self {
            _group: group,
            _child: child,
            input,
            lines: Lines::new(output),
        })
    }

    /// Give it a line. What it says meanwhile waits.
    async fn says(&mut self, line: &[u8]) -> Result<(), Over> {
        let says = async {
            self.input.write_all(line).await?;
            self.input.write_all(b"\n").await
        };
        let said = tokio::time::timeout(LISTENS_WITHIN, says).await;
        said.map_err(|_| TOO_SLOW)?.map_err(|_| ENDED)?;
        Ok(())
    }
}

/// What it writes, a line at a time.
struct Lines {
    from: BufReader<ChildStdout>,
    line: Vec<u8>,
    /// How much was read in the second that began then.
    second: (Instant, usize),
}

impl Lines {
    fn new(from: ChildStdout) -> Self {
        Self {
            from: BufReader::with_capacity(64 * 1024, from),
            line: Vec::new(),
            second: (Instant::now(), 0),
        }
    }

    /// The next line. What was read of it stays when this is dropped.
    async fn next(&mut self) -> Result<Vec<u8>, &'static str> {
        loop {
            self.waits().await;
            let read = self.from.fill_buf().await.map_err(|_| ENDED)?;
            if read.is_empty() {
                return Err(ENDED);
            }
            let end = read.iter().position(|byte| *byte == b'\n');
            let takes = end.map_or(read.len(), |end| end + 1);
            let part = read.get(..end.unwrap_or(takes)).unwrap_or_default();
            if self.line.len() + part.len() > MAX_LINE_BYTES {
                return Err(TOO_LONG);
            }
            self.line.extend_from_slice(part);
            self.from.consume(takes);
            self.second.1 += takes;
            if end.is_some() {
                return Ok(std::mem::take(&mut self.line));
            }
        }
    }

    /// Until there is room in a second.
    async fn waits(&mut self) {
        let ends = self.second.0 + Duration::from_secs(1);
        if self.second.1 >= MAX_BYTES_A_SECOND {
            sleep_until(ends).await;
        }
        if ends <= Instant::now() {
            self.second = (Instant::now(), 0);
        }
    }
}

#[cfg(test)]
#[path = "program_tests.rs"]
mod tests;
