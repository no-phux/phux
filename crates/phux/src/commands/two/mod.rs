//! The verbs on a 2.0 server.
//!
//! A 1.x server is asked by its own program, before anything here
//! ([`super::own_program`]). A 2.0 one gets the verb from here, from the one
//! table in [`verb`]. All of them have a [`Two`] and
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
mod chat;
mod clipboard;
mod cp;
mod declared;
mod doctor;
mod document;
mod download;
mod enter;
mod film;
mod fork;
mod forward;
mod git;
mod guests;
mod launch;
mod look;
pub(crate) mod ls;
mod migrate;
mod mission;
mod named;
mod notices;
mod old;
mod open;
mod open_url;
mod organize;
mod paste;
mod pieces;
mod place;
pub(crate) mod play;
pub(crate) mod project;
mod rec;
mod refusals;
mod reopen;
mod resource;
mod restore;
mod search;
mod send_keys;
mod share;
mod show;
mod snapshot;
mod start;
pub(crate) mod started;
mod tag;
mod turn;
mod upload;
mod view;
mod wait;
mod watch;
mod web;
mod wheel;
mod window;
pub(crate) mod worktree;

pub(crate) use archive::share;
pub(crate) use refusals::no_share_only;
use refusals::{
    LIST, no_acp, no_agent_command, no_command, no_execution, no_page_mirror, no_tree_command,
    not_here, without,
};

pub(crate) use again::what_it_runs;
pub(crate) use agents::agents_there;
pub(crate) use attach::no_session;
pub(crate) use chat::{chat_to_share, said_there};
pub(crate) use doctor::doctor;
pub(crate) use guests::{Invited, guests_block, what_starts};
pub(crate) use migrate::migrate;
pub(crate) use named::{names, session_of};
pub(crate) use old::after_update;
pub(crate) use share::{link_to, says_how_it_opens};

use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use phux_client::attach::AttachError;
use phux_client::attach::connection::installed_deadline;
use phux_client::blocks::{Link, LinkError};
use phux_client::contract::socket_denied_remedy;
use phux_config::socket::{default_socket_path, is_line_one};
use phux_protocol::v2::Declaration;
use tokio::runtime::Runtime;
use tokio::time::error::Elapsed;

use crate::commands::agent::AgentAction;
use crate::commands::agent::action_flags::ExplainFlags;
use crate::commands::approvals::read_id;
use crate::commands::chat::ChatAction;
use crate::commands::json_err::{Refusal, codes};
use crate::commands::new::check_name;
use crate::commands::status::not_running;
use crate::commands::update::handoff::typed_at;
use crate::commands::{
    AgentArgs, ChatArgs, Command, DoctorArgs, KillArgs, LaunchArgs, RecOpts, StatusArgs,
    socketless_verb, verb_remote,
};
use crate::exit_codes::{EXIT_FAILURE, EXIT_UNREACHABLE, EXIT_USAGE};

pub(crate) use self::mission::{mission_boards, mission_declaration};

pub(crate) use doctor::{audit_failures, checklist_of, permissions};
pub(crate) use enter::{attach_there, begin_there};

/// A verb's connection to a 2.0 server, and how it answers.
pub(crate) struct Two {
    pub(crate) link: Link,
    pub(crate) json: bool,
    /// Where the server listens.
    socket: PathBuf,
}

type Done = Result<ExitCode, Refusal>;

/// Run `command` on the server at `socket`. `Err` gives it back: this is
/// nothing a server is asked for.
pub(crate) fn run(command: Command, socket: Option<&Path>) -> Result<ExitCode, Box<Command>> {
    if socketless_verb(&command).is_some()
        || verb_remote(&command).is_some()
        || stays(&command)
        || is_far(&command, socket)
        || recorded_already(&command)
    {
        return Err(Box::new(command));
    }
    if let Some(code) = misused(&command) {
        return Ok(code);
    }
    let socket = socket.map_or_else(default_socket_path, Path::to_owned);
    // Who only looks begins nothing, so a server would have nothing to show.
    let starts = match &command {
        Command::Attach(args) => !args.viewer,
        Command::New(_) => true,
        _ => false,
    };
    let (runtime, two) = match there(socket.clone(), starts) {
        Ok(there) => there,
        Err(code) => return Ok(code),
    };
    if two.is_err() && matches!(command, Command::Version(_)) {
        about::client_version();
    }
    if let (Command::Status(StatusArgs { json }), Err(why)) = (&command, &two)
        && json.json
        && why.err.code == codes::NO_SERVER
    {
        return Ok(not_running(&why.err, &socket));
    }
    Ok(done(runtime, two, |two| verb(two, command)))
}

/// Refuse what is wrong as it was typed, before a server is asked or started.
fn misused(command: &Command) -> Option<ExitCode> {
    let json = crate::json_output_requested();
    let why = match command {
        Command::New(args) => check_name(args.name.as_ref().or(args.session.as_ref())?).err()?,
        Command::Upload(args) => upload::check(args).err()?,
        Command::Cp(args) => cp::ends(args).err()?,
        Command::Download(args) => return download::asked(args, json).err(),
        Command::Approve(args) => read_id("approve", &args.id).err()?,
        Command::Deny(args) => read_id("deny", &args.id).err()?,
        _ => return None,
    };
    Some(why.emit(json))
}

/// `phux` alone, which shows a session.
pub(crate) fn alone(socket: Option<&Path>, rec: &RecOpts) -> ExitCode {
    let socket = socket.map_or_else(default_socket_path, Path::to_owned);
    match there(socket, true) {
        Ok((runtime, two)) => done(runtime, two, |two| attach::alone(two, rec)),
        Err(code) => code,
    }
}

/// Say that `command` can't be done here.
pub(crate) fn refused(command: &Command) -> ExitCode {
    no_command(command).emit(crate::json_output_requested())
}

/// The server on `socket`, or why it can't be asked. Whoever wants to see or
/// make a session (`starts`) is not told to start the server of this computer
/// first.
fn there(socket: PathBuf, starts: bool) -> Result<(Runtime, Result<Two, Refusal>), ExitCode> {
    let json = crate::json_output_requested();
    let runtime = super::cli_runtime()?;
    let is_way = super::attach::far::is_way(&socket);
    let link = if !is_way && is_line_one(&socket) {
        Err(old::no_line_two(&socket))
    } else if starts && !is_way {
        let link = started::started(&runtime, &socket, json);
        if link.is_ok() && !json {
            old::say(&socket);
        }
        link
    } else {
        runtime.block_on(connect(&socket))
    };
    let two = link.map(|link| Two { link, json, socket });
    Ok((runtime, two))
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
            || args.ssh.is_some()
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
            | Command::HostStatsWorker { .. }
            | Command::Keeper { .. }
            // Git's own, but for the session a worktree has.
            | Command::Worktree(_)
            // Files of this computer, but for the session a checkout has.
            | Command::Project(_)
            // None that runs is as good as one that was ended.
            | Command::Kill(KillArgs { server: true, .. })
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
            // Asks only where the server listens.
            | Command::Pair(_)
            // These go on as a `pair` and an `attach`.
            | Command::Chat(ChatArgs {
                action: ChatAction::Invite { .. } | ChatAction::Join { .. }
            })
            | Command::Relay(_)
            // Mail and claims are in a store of their own.
            | Command::PreviewUpgrade(_)
            // A script asks what server there is once it runs.
            | Command::Lua(_)
            // Asks one only to start an agent.
            | Command::Migrate(_)
            | Command::Plugin(_)
            | Command::Pick(_)
            | Command::Play(_)
            | Command::Doctor(DoctorArgs { reboot: false, .. })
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

/// What is wrong with a way to another computer, which said `why`.
fn no_way(socket: &Path, why: Refusal) -> Refusal {
    use super::attach::far::{asked_at, failed};
    match asked_at(socket) {
        // Here it only hung up. Whoever carries it there knows more.
        Some(computer) if why.err.code == codes::NO_SERVER => failed(
            &computer,
            &AttachError::Io(io::Error::other(why.err.message)),
        ),
        _ => why,
    }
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
                // Not `connect`, which asks whether it is a 1.x one: it was not.
                let within = answers_within();
                let met = tokio::time::timeout(within, greeted(&self.socket)).await;
                if let Ok(Ok(link)) = met {
                    return link.answers_within(within);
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

/// How long a server has for its welcome, and may say nothing while a request
/// waits, as `PHUX_TIMEOUT` says.
fn answers_within() -> Duration {
    installed_deadline().unwrap_or(Duration::MAX)
}

pub(crate) async fn connect(socket: &Path) -> Result<Link, Refusal> {
    let met = connect_within(socket, answers_within()).await;
    met.map_err(|why| no_way(socket, why))
}

/// What the creators that the server on `socket` knows declared to it. `None`:
/// no 2.0 server answers there.
pub(crate) async fn declared_to(socket: &Path, within: Duration) -> Option<Vec<Declaration>> {
    let mut link = connect_within(socket, within).await.ok()?;
    let lines = link.creators().await.ok()?;
    let declared = lines.iter().filter_map(|line| line.declared.as_ref());
    Some(declared.cloned().collect())
}

async fn connect_within(socket: &Path, within: Duration) -> Result<Link, Refusal> {
    let met = match tokio::time::timeout(within, greeted(socket)).await {
        Ok(Err(why)) if why.is_lost() && super::attach::far::is_old(socket).await => {
            Ok(Err(LinkError::Old))
        }
        met => met,
    };
    judged(socket, within, met)
}

/// What a person is told when a server was not met.
fn judged(
    socket: &Path,
    within: Duration,
    met: Result<Result<Link, LinkError>, Elapsed>,
) -> Result<Link, Refusal> {
    let why = match met {
        Ok(Ok(link)) => return Ok(link.answers_within(within)),
        Ok(Err(LinkError::Old)) => {
            use super::attach::far::{asked, asked_at};
            old::there(asked_at(socket).or_else(asked).as_deref())
        }
        Ok(Err(why @ LinkError::Newer)) => why.into(),
        Ok(Err(LinkError::Io(why)))
            if old::is_nobody(&why) && !super::attach::far::is_way(socket) =>
        {
            old::none_answers(socket)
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
            look(socket),
            EXIT_FAILURE,
        ),
        Err(_) => Refusal::new(
            codes::TIMEOUT,
            format!(
                "the server at {} did not answer within {} s",
                socket.display(),
                within.as_secs_f64()
            ),
            look(socket),
            EXIT_UNREACHABLE,
        ),
    };
    Err(why)
}

/// What finds out why a server that is there is not met.
fn look(socket: &Path) -> String {
    if super::attach::far::is_way(socket) {
        return "`phux host ls` says how each computer is".to_owned();
    }
    let doctor = typed_at(socket, "doctor");
    format!("`{doctor}` looks for what is wrong")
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
        other => Box::pin(with_files(two, other)).await,
    }
}

/// The verbs that read or write files where the server is.
async fn with_files(two: Two, command: Command) -> Done {
    match command {
        Command::Cp(args) => cp::run(two, args).await,
        Command::Download(args) => download::run(two, args).await,
        Command::Forward(args) => Box::pin(forward::run(two, args)).await,
        Command::Git(args) => git::run(two, args).await,
        Command::Organize(args) => organize::run(two, args).await,
        Command::Share(args) => share::run(two, args).await,
        Command::Upload(args) => upload::run(two, args).await,
        other => Box::pin(in_a_block(two, other)).await,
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
        Command::Show(args) => show::run(two, args).await,
        Command::Signal(args) => wheel::signal(two, args).await,
        Command::Snapshot(args) => snapshot::run(two, args).await,
        Command::Take(args) => wheel::take(two, args).await,
        Command::Wait(args) => wait::wait(two, args).await,
        other => Box::pin(for_a_person(two, other)).await,
    }
}

/// The verbs that ask a person, tell one, or wait for either.
async fn for_a_person(two: Two, command: Command) -> Done {
    match command {
        Command::Agent(args) => asks::agent(two, args).await,
        Command::Approvals(_) => approvals::list(two).await,
        Command::Approve(args) => approvals::approve(two, args).await,
        Command::Ask(args) => ask::run(two, args).await,
        Command::Chat(args) => chat::run(two, args.action).await,
        Command::Clipboard(args) => clipboard::run(two, args).await,
        Command::Deny(args) => approvals::deny(two, args).await,
        Command::Notify(args) => asks::notify(two, args).await,
        Command::NotifyMode(args) => notices::run(two, args).await,
        Command::Mission(args) => mission::run(two, args).await,
        Command::On(args) => watch::on(two, args).await,
        Command::OpenUrl(args) => open_url::run(two, args).await,
        Command::Seen(args) => look::seen(two, args).await,
        Command::Watch(args) => watch::watch(two, args).await,
        Command::Web(args) => web::run(two, args).await,
        other => to_keep(two, other).await,
    }
}

/// The verbs that keep what is there, and bring it back.
async fn to_keep(two: Two, command: Command) -> Done {
    match command {
        Command::Archive(args) => archive::run(two, args).await,
        Command::Rec(args) => rec::run(two, args).await,
        Command::Restore(args) => restore::run(two, args).await,
        other => Err(no_command(&other)),
    }
}
