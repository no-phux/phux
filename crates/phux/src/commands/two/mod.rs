//! The verbs on a 2.0 server.
//!
//! What the socket is called says which kind of server there is
//! ([`is_line_two`]). On a 1.x one the verb goes on as ever. A 2.0 one gets it
//! from here, from the one table in [`verb`]. All of them have a [`Two`] and
//! give an exit code or a [`Refusal`], which carries what the server said:
//! its reason is `error.cause_code`.
//!
//! What a target means is worked out in [`aim`], for every verb the same. A
//! verb that can only be done to some blocks finds that out from what the
//! block's creator declares, never from its name.

mod about;
mod again;
mod agent_log;
mod agent_read;
mod agents;
mod aim;
mod approvals;
mod archive;
mod ask;
mod asks;
mod attach;
mod change;
mod declared;
mod doctor;
mod download;
mod fork;
mod git;
mod launch;
mod look;
mod ls;
mod named;
mod old;
mod open;
mod paste;
mod place;
mod rec;
mod reopen;
mod resource;
mod restore;
mod search;
mod send_keys;
mod snapshot;
mod start;
mod started;
mod tag;
mod turn;
mod upload;
mod view;
mod wait;
mod watch;
mod wheel;
pub(crate) mod worktree;

pub(crate) use doctor::doctor;
pub(crate) use named::{names, session_of};

use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use phux_client::attach::AttachError;
use phux_client::blocks::{Link, LinkError};
use phux_client::contract::socket_denied_remedy;
use phux_config::socket::{default_socket_path, is_line_two};
use phux_protocol::v2::server::Failure;
use phux_protocol::wire::frame::ErrorCode;
use tokio::runtime::Runtime;
use tokio::time::error::Elapsed;

use crate::commands::agent::AgentAction;
use crate::commands::agent::action_flags::ExplainFlags;
use crate::commands::attach::far::{Ends, Far, Takes, failed, linked};
use crate::commands::json_err::{CliError, Refusal, codes};
use crate::commands::rec::RecordSpec;
use crate::commands::{AgentArgs, Command, LaunchArgs, RecOpts, socketless_verb, verb_remote};
use crate::exit_codes::{EXIT_FAILURE, EXIT_UNREACHABLE, EXIT_USAGE};

/// How long a server has for its welcome.
const WELCOME: Duration = Duration::from_secs(5);
/// The same for one that is started first, on another computer.
const STARTS_WITHIN: Duration = Duration::from_secs(20);

/// A verb's connection to a 2.0 server, and how it answers.
pub(crate) struct Two {
    pub(crate) link: Link,
    pub(crate) json: bool,
    /// Where the server listens.
    socket: PathBuf,
}

type Done = Result<ExitCode, Refusal>;

/// Run `command` if `socket` is one of a 2.0 server. `Err` gives it
/// back: it is not, or this is nothing a server is asked for.
pub(crate) fn run(command: Command, socket: Option<&Path>) -> Result<ExitCode, Box<Command>> {
    if socketless_verb(&command).is_some()
        || verb_remote(&command).is_some()
        || stays(&command)
        || is_far(&command, socket)
        || recorded_already(&command)
    {
        return Err(Box::new(command));
    }
    let socket = socket.map_or_else(default_socket_path, Path::to_owned);
    let starts = matches!(command, Command::Attach(_) | Command::New(_));
    let Some((runtime, two)) = there(socket, starts) else {
        return Err(Box::new(command));
    };
    Ok(done(runtime, two, |two| verb(two, command)))
}

/// `phux` alone, which shows a session. `None` when `socket` is not one of a
/// 2.0 server.
pub(crate) fn alone(socket: Option<&Path>, rec: &RecOpts) -> Option<ExitCode> {
    let socket = socket.map_or_else(default_socket_path, Path::to_owned);
    let (runtime, two) = there(socket, true)?;
    Some(done(runtime, two, |two| attach::alone(two, rec)))
}

/// `phux attach` on another computer, which has to run 2.0 too.
pub(crate) fn attach_there(
    computer: &str,
    session: Option<String>,
    rec: Option<&RecordSpec>,
) -> ExitCode {
    let runtime = match super::cli_runtime() {
        Ok(runtime) => runtime,
        Err(code) => return code,
    };
    let (far, link) = match enter(&runtime, computer, Ends::Never) {
        Ok(entered) => entered,
        Err(refusal) => return refusal.emit(false),
    };
    let two = Two {
        link,
        json: false,
        socket: far.socket().to_owned(),
    };
    done(runtime, Ok(two), |two| {
        attach::there(two, computer, session, rec)
    })
}

/// The way to `computer` for a new session there.
pub(crate) fn begin_there(computer: &str, ends: Ends) -> Result<Far, Refusal> {
    let runtime = super::build_cli_runtime().map_err(|why| {
        let message = format!("no connection can be made: {why}");
        Refusal::new(codes::CLI_ERROR, message, "", EXIT_FAILURE)
    })?;
    enter(&runtime, computer, ends).map(|(far, _)| far)
}

/// Go to `computer` for a person who wants to be there. If no server runs
/// there it is started, as it is here, and that is said.
fn enter(runtime: &Runtime, computer: &str, ends: Ends) -> Result<(Far, Link), Refusal> {
    let greet = |far: Far, within| {
        let link = runtime.block_on(connect_within(far.socket(), within));
        let link = link.map_err(|why| match why.err.code {
            codes::UNSUPPORTED_SERVER => why,
            _ => failed(computer, &AttachError::Disconnected),
        });
        link.map(|link| (far, link))
    };
    let far = Far::open(computer, Takes::Targets, ends)?;
    match greet(far, WELCOME) {
        Err(why) if why.err.code == codes::NO_SERVER && linked(computer).is_none() => {}
        greeted => return greeted,
    }
    let far = Far::start(computer, Takes::Targets, ends)?;
    let entered = greet(far, STARTS_WITHIN)?;
    info!("started phux on {computer}");
    Ok(entered)
}

/// The 2.0 server on `socket`, or why it can't be asked. `None` when it is
/// none. Whoever wants to see or make a session (`starts`) is not told to start
/// the server of this computer first, as on a 1.x one.
fn there(socket: PathBuf, starts: bool) -> Option<(Runtime, Result<Two, Refusal>)> {
    let json = crate::json_output_requested();
    // The verb says so itself when there is none.
    let runtime = super::build_cli_runtime().ok()?;
    let is_here = is_line_two(&socket) && !super::attach::far::is_way(&socket);
    let link = if starts && is_here {
        let link = started::started(&runtime, &socket, json);
        if link.is_ok() && !json {
            old::say(&socket);
        }
        link
    } else {
        runtime.block_on(reach(&socket)).transpose()?
    };
    let two = link.map(|link| Two { link, json, socket });
    Some((runtime, two))
}

fn done<F: Future<Output = Done>>(
    runtime: Runtime,
    two: Result<Two, Refusal>,
    verb: impl FnOnce(Two) -> F,
) -> ExitCode {
    let done = two.and_then(|two| runtime.block_on(verb(two)));
    // A read of the terminal may still wait for a key.
    runtime.shutdown_background();
    done.unwrap_or_else(|refusal| refusal.emit(crate::json_output_requested()))
}

/// A `phux rec` that asks no server: a mark, a cast to render again, or one that
/// says no file.
const fn recorded_already(command: &Command) -> bool {
    let Command::Rec(args) = command else {
        return false;
    };
    args.action.is_some() || args.from.is_some() || args.out.is_none()
}

/// An attach that names its server by more than the socket.
fn is_far(command: &Command, socket: Option<&Path>) -> bool {
    matches!(command, Command::Attach(args)
        if args.quic.is_some()
            || args.ws.is_some()
            || args.code.is_some()
            || socket.is_none()
                && args.session.as_deref().is_some_and(super::attach::far::is_elsewhere))
}

/// Those that say themselves what kind of server there is, need none, or only
/// carry bytes between two that know.
const fn stays(command: &Command) -> bool {
    matches!(
        command,
        Command::Server(_)
            | Command::AgentStatsWorker { .. }
            // Git's own, but for the session a worktree has.
            | Command::Worktree(_)
            // Read or kept here.
            | Command::Agent(AgentArgs {
                action: AgentAction::Usage { .. }
                    | AgentAction::Stats { .. }
                    | AgentAction::Explain { flags: ExplainFlags { file: Some(_), .. } }
            })
            // Read from the plugins here.
            | Command::Launch(LaunchArgs { list: true, .. } | LaunchArgs { print: true, .. })
            | Command::Creator(_)
            | Command::Audit(_)
            // Tasks, mail and claims are in a store of their own.
            | Command::Mission(_)
            | Command::PreviewUpgrade(_)
            // A script asks what server there is once it runs.
            | Command::Lua(_)
            | Command::Plugin(_)
            | Command::Pick(_)
            | Command::Play(_)
            | Command::Doctor(_)
            | Command::Update(_)
            | Command::Upgrade(_)
            | Command::Channel(_)
            | Command::Service(_)
            | Command::Config(_)
            | Command::Theme(_)
            | Command::Omarchy(_)
            | Command::StdioBridge(_)
            | Command::HostPipe(_)
            | Command::AgentPipe(_)
            | Command::Bootstrap(_)
    )
}

/// The 2.0 server on `socket`. `None` when it is none.
async fn reach(socket: &Path) -> Result<Option<Link>, Refusal> {
    // What a way to another computer is called says nothing of the server there.
    let is_way = super::attach::far::is_way(socket);
    if !is_way && !is_line_two(socket) {
        return Ok(None);
    }
    match connect(socket).await {
        Ok(link) => Ok(Some(link)),
        // The verb says what is wrong with the way. A 1.x server here has the
        // verbs for one there.
        Err(why)
            if is_way
                && (why.err.code != codes::UNSUPPORTED_SERVER
                    || !is_line_two(&default_socket_path())) =>
        {
            Ok(None)
        }
        Err(why) => Err(why),
    }
}

/// The server on that computer speaks 1.x.
fn old(computer: Option<&str>) -> Refusal {
    let whose = computer.map_or_else(|| "this server".to_owned(), |name| format!("'{name}'"));
    let message = format!("{whose} runs phux 1.x, and this computer 2.0");
    let remedy = "run `phux update` there";
    Refusal::new(codes::UNSUPPORTED_SERVER, message, remedy, EXIT_USAGE)
}

/// A server that is replaced just then hangs up, and the next one answers.
async fn greeted(socket: &Path) -> Result<Link, LinkError> {
    match Link::connect(socket, "phux").await {
        Err(LinkError::Over(_)) => Link::connect(socket, "phux").await,
        link => link,
    }
}

/// How long a server that is started again may take.
const BACK_WITHIN: Duration = Duration::from_secs(10);
const LOOK_AGAIN: Duration = Duration::from_millis(100);

impl Two {
    /// Reach the server that takes the place of the one that has just gone.
    async fn next_server(&self) -> Option<Link> {
        let reach = async {
            loop {
                if let Ok(link) = connect(&self.socket).await {
                    return link;
                }
                tokio::time::sleep(LOOK_AGAIN).await;
            }
        };
        tokio::time::timeout(BACK_WITHIN, reach).await.ok()
    }

    /// Connect once more, after the server was replaced, and watch what was
    /// watched.
    async fn again(&mut self) -> Result<(), Refusal> {
        let watched = self.link.watched();
        self.link = connect(&self.socket).await?;
        if let Some(session) = watched {
            self.link.watch(session).await?;
        }
        Ok(())
    }
}

pub(crate) async fn connect(socket: &Path) -> Result<Link, Refusal> {
    connect_within(socket, WELCOME).await
}

async fn connect_within(socket: &Path, within: Duration) -> Result<Link, Refusal> {
    judged(socket, tokio::time::timeout(within, greeted(socket)).await)
}

/// What a person is told when a server was not met.
fn judged(socket: &Path, met: Result<Result<Link, LinkError>, Elapsed>) -> Result<Link, Refusal> {
    let why = match met {
        Ok(Ok(link)) => return Ok(link),
        Ok(Err(LinkError::Refused(no))) if no.code == ErrorCode::VersionIncompatible => {
            old(super::attach::far::asked().as_deref())
        }
        // One runs there, as far as this can tell.
        Ok(Err(LinkError::Io(why))) if why.kind() == io::ErrorKind::PermissionDenied => {
            let forbids = "a sandbox may forbid it: allow this socket there, or run phux outside";
            let remedy = socket_denied_remedy(&why, socket).unwrap_or_else(|| forbids.to_owned());
            let message = format!("phux may not open the socket {}: {why}", socket.display());
            Refusal::new(codes::TRANSPORT, message, remedy, EXIT_FAILURE)
        }
        // A 1.x phux is never started in its place.
        Ok(Err(why)) => Refusal::new(
            codes::NO_SERVER,
            format!("no phux 2.0 server answers at {}: {why}", socket.display()),
            "",
            EXIT_FAILURE,
        ),
        Err(_) => Refusal::new(
            codes::TIMEOUT,
            format!("the server at {} does not answer", socket.display()),
            "",
            EXIT_UNREACHABLE,
        ),
    };
    Err(why)
}

/// The table of verbs, except for [`with_files`] and those after it.
async fn verb(two: Two, command: Command) -> Done {
    match command {
        Command::Attach(args) => attach::run(two, args).await,
        Command::Detach(args) => change::detach(two, args).await,
        Command::InsertPane(args) => place::insert(two, args).await,
        Command::Kill(args) => change::kill(two, args).await,
        Command::Launch(args) => launch::run(two, args).await,
        Command::Lock(args) => change::lock(two, args).await,
        Command::Ls(args) => ls::run(two, args).await,
        Command::Mv(args) => place::mv(two, args).await,
        Command::New(args) => open::new(two, args).await,
        Command::Relaunch(args) => again::run(two, args).await,
        Command::Rename(args) => change::rename(two, args).await,
        Command::Reopen(_) => reopen::run(two).await,
        Command::Rm(args) => change::rm(two, args).await,
        Command::Slot(args) => place::slot(two, args).await,
        Command::Spawn(args) => open::spawn(two, args).await,
        Command::Status(args) => about::status(two, args).await,
        Command::SwapPane(args) => place::swap(two, args).await,
        Command::Tag(args) => tag::run(two, args).await,
        Command::Unlock(args) => change::unlock(two, args).await,
        Command::Version(args) => Ok(about::version(&two, &args)),
        Command::Whoami(args) => about::whoami(two, args).await,
        other => with_files(two, other).await,
    }
}

/// The verbs that read or write files where the server is.
async fn with_files(two: Two, command: Command) -> Done {
    match command {
        Command::Download(args) => download::run(two, args).await,
        Command::Git(args) => git::run(two, args).await,
        Command::Upload(args) => upload::run(two, args).await,
        other => in_a_block(two, other).await,
    }
}

/// The verbs for what runs in a block.
async fn in_a_block(two: Two, command: Command) -> Done {
    match command {
        Command::Give(args) => wheel::give(two, args).await,
        Command::Paste(args) => paste::run(two, args).await,
        Command::Resource(args) => resource::run(two, args).await,
        Command::Resize(args) => wheel::resize(two, args).await,
        Command::Run(args) => wait::run(two, args).await,
        Command::Search(args) => search::run(two, args).await,
        Command::SendKeys(args) => send_keys::run(two, args).await,
        Command::Signal(args) => wheel::signal(two, args).await,
        Command::Snapshot(args) => snapshot::run(two, args).await,
        Command::Take(args) => wheel::take(two, args).await,
        Command::Wait(args) => wait::wait(two, args).await,
        other => for_a_person(two, other).await,
    }
}

/// The verbs that ask a person, tell one, or wait for either.
async fn for_a_person(two: Two, command: Command) -> Done {
    match command {
        Command::Agent(args) => asks::agent(two, args).await,
        Command::Approvals(_) => approvals::list(two).await,
        Command::Approve(args) => approvals::approve(two, args).await,
        Command::Ask(args) => ask::run(two, args).await,
        Command::Deny(args) => approvals::deny(two, args).await,
        Command::Notify(args) => asks::notify(two, args).await,
        Command::On(args) => watch::on(two, args).await,
        Command::Seen(args) => look::seen(two, args).await,
        Command::Watch(args) => watch::watch(two, args).await,
        Command::Api(_) | Command::Terminal(_) => Err(replaced()),
        other => to_keep(two, other).await,
    }
}

/// The verbs that keep what is there, and bring it back.
async fn to_keep(two: Two, command: Command) -> Done {
    match command {
        Command::Archive(args) => archive::run(two, args).await,
        Command::Rec(args) => rec::run(two, args).await,
        Command::Restore(args) => restore::run(two, args).await,
        _ => Err(not_yet("this command")),
    }
}

/// The JSON requests of 1.x name arrangements and activations, which 2.0 does
/// not have. These two do the same.
fn replaced() -> Refusal {
    let message = "a phux 2.0 server does not take these requests";
    let remedy = "`phux spawn --json --idempotency-key KEY` opens a terminal, and the same key \
                  again gives the same answer; `phux resource wait` says how its program ended";
    Refusal::new(codes::UNSUPPORTED_SERVER, message, remedy, EXIT_USAGE)
}

/// `what` is not done on a 2.0 server yet.
fn not_yet(what: &str) -> Refusal {
    let message = format!("{what} does not work on a phux 2.0 server yet");
    Refusal::new(codes::UNSUPPORTED_SERVER, message, "", EXIT_USAGE)
}

/// Refuse the flags that were given and are not done on a 2.0 server yet.
fn without(flags: &[(&str, bool)]) -> Result<(), Refusal> {
    let given = flags.iter().find(|(_, given)| *given);
    given.map_or(Ok(()), |(flag, _)| Err(not_yet(&format!("`{flag}`"))))
}

impl From<LinkError> for Refusal {
    fn from(why: LinkError) -> Self {
        let message = why.to_string();
        match why {
            LinkError::Refused(failed) => {
                let unknown = failed.outcome == Some(Failure::Unknown);
                let code = match failed.code {
                    _ if unknown => codes::OUTCOME_UNKNOWN,
                    ErrorCode::NotFound => codes::NO_SUCH_TARGET,
                    ErrorCode::PermissionDenied => codes::PERMISSION_DENIED,
                    _ => codes::CLI_ERROR,
                };
                let exit = if failed.code == ErrorCode::NotFound {
                    EXIT_FAILURE
                } else {
                    EXIT_USAGE
                };
                let reason = failed.refusal.map(|refusal| refusal.reason);
                let remedy = if reason.as_deref() == Some("nothing_to_show") {
                    Some("if it has ended, `phux relaunch @N` starts it again")
                } else {
                    // Said when a change named something on another computer.
                    (failed.code == ErrorCode::NotFound)
                        .then(super::attach::far::by_number)
                        .flatten()
                };
                let error = CliError::new(code, message, remedy.unwrap_or_default());
                Self::from_error(
                    match reason {
                        Some(reason) => error.with_cause_code(reason),
                        None => error,
                    },
                    exit,
                )
            }
            LinkError::NotOne(not_one) if not_one.candidates.is_empty() => {
                Self::new(codes::NO_SUCH_TARGET, message, LIST, EXIT_FAILURE)
            }
            LinkError::NotOne(_) => Self::new(codes::AMBIGUOUS_TARGET, message, "", EXIT_USAGE),
            LinkError::Io(_) | LinkError::Over(_) | LinkError::Dismissed => {
                Self::new(codes::SERVER_DISCONNECTED, message, "", EXIT_FAILURE)
            }
            LinkError::Nonsense(_) => Self::new(codes::TRANSPORT, message, "", EXIT_FAILURE),
        }
    }
}

/// Where to find what there is.
const LIST: &str = "`phux ls` lists the sessions, and `phux ls SESSION` what is in one";
