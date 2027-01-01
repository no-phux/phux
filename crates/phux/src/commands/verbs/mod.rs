//! What each verb does.
//!
//! A 1.x server is asked by its own program, before anything here
//! ([`super::own_program`]). A 2.0 one gets the verb from here, from the one
//! table in [`verb`]. All of them have a [`Server`] and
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
mod agent_session;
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
mod met;
mod migrate;
mod mission;
mod named;
mod notices;
pub(crate) mod old;
mod open;
mod open_url;
mod opener;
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
use met::{connect_within, judged};
pub(crate) use migrate::migrate;
pub(crate) use named::{names, session_of};
pub(crate) use old::after_update;
pub(crate) use resource::verb_label;
pub(crate) use share::{CertificateState, certificate_state, link_to, says_how_it_opens};

use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use phux_client::attach::AttachError;
use phux_client::attach::connection::installed_deadline;
use phux_client::blocks::{Link, LinkError};
use phux_config::socket::{default_socket_path, is_line_one};
use phux_core::SessionKey;
use phux_protocol::v2::Declaration;
use tokio::runtime::Runtime;

use crate::commands::agent::AgentAction;
use crate::commands::agent::action_flags::ExplainFlags;
use crate::commands::approvals::read_id;
use crate::commands::chat::ChatAction;
use crate::commands::json_err::{Refusal, codes};
use crate::commands::new::check_name;
use crate::commands::status::not_running;
use crate::commands::{
    AgentArgs, ChatArgs, Command, DoctorArgs, KillArgs, LaunchArgs, RecOpts, StatusArgs,
    socketless_verb, verb_remote,
};
use crate::exit_codes::{EXIT_FAILURE, EXIT_UNREACHABLE, EXIT_USAGE};

pub(crate) use self::mission::{mission_boards, mission_declaration};

pub(crate) use doctor::{audit_failures, checklist_of, permissions};
pub(crate) use enter::{attach_there, begin_there};

/// A verb's connection to the server, and how it answers.
pub(crate) struct Server {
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
    let (runtime, server) = match there(socket.clone(), starts) {
        Ok(there) => there,
        Err(code) => return Ok(code),
    };
    if server.is_err() && matches!(command, Command::Version(_)) {
        about::client_version();
    }
    if let (Command::Status(StatusArgs { json }), Err(why)) = (&command, &server)
        && json.json
        && why.err.code == codes::NO_SERVER
    {
        return Ok(not_running(&why.err, &socket));
    }
    Ok(done(runtime, server, |server| verb(server, command)))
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
        Ok((runtime, server)) => done(runtime, server, |server| attach::alone(server, rec)),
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
fn there(socket: PathBuf, starts: bool) -> Result<(Runtime, Result<Server, Refusal>), ExitCode> {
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
    let server = link.map(|link| Server { link, json, socket });
    Ok((runtime, server))
}

fn done<F: Future<Output = Done>>(
    runtime: Runtime,
    server: Result<Server, Refusal>,
    verb: impl FnOnce(Server) -> F,
) -> ExitCode {
    let done = server.and_then(|server| runtime.block_on(verb(server)));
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

impl Server {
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
            self.keep(session).await?;
        }
        Ok(())
    }

    /// Keep the records of the session with this key. Each server that answers
    /// may be replaced before it has said them.
    async fn keep(&mut self, session: SessionKey) -> Result<(), Refusal> {
        let until = Instant::now() + BACK_WITHIN;
        loop {
            match self.link.watch(session).await {
                Err(why) if why.is_lost() && Instant::now() < until => {
                    tokio::time::sleep(LOOK_AGAIN).await;
                    self.link = connect(&self.socket).await?;
                }
                watched => return Ok(watched?),
            }
        }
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

/// The table of verbs, except for [`with_files`] and those after it.
async fn verb(server: Server, command: Command) -> Done {
    match command {
        Command::Attach(args) => attach::run(server, args).await,
        Command::Detach(args) => change::detach(server, args).await,
        Command::InsertPane(args) => place::insert(server, args).await,
        Command::Kill(args) => change::kill(server, args).await,
        Command::Launch(args) => launch::run(server, args).await,
        Command::Lock(args) => change::lock(server, args).await,
        Command::Ls(args) => ls::run(server, args).await,
        Command::Mv(args) => place::mv(server, args).await,
        Command::New(args) => open::new(server, args).await,
        Command::Relaunch(args) => again::run(server, args).await,
        Command::Rename(args) => change::rename(server, args).await,
        Command::Reopen(_) => reopen::run(server).await,
        Command::Rm(args) => change::rm(server, args).await,
        Command::Slot(args) => place::slot(server, args).await,
        Command::Spawn(args) => open::spawn(server, args).await,
        Command::Status(args) => about::status(server, args).await,
        Command::SwapPane(args) => place::swap(server, args).await,
        Command::Tag(args) => tag::run(server, args).await,
        Command::Unlock(args) => change::unlock(server, args).await,
        Command::Version(args) => Ok(about::version(&server, &args)),
        Command::Whoami(args) => about::whoami(server, args).await,
        other => Box::pin(with_files(server, other)).await,
    }
}

/// The verbs that read or write files where the server is.
async fn with_files(server: Server, command: Command) -> Done {
    match command {
        Command::Cp(args) => cp::run(server, args).await,
        Command::Download(args) => download::run(server, args).await,
        Command::Forward(args) => Box::pin(forward::run(server, args)).await,
        Command::Git(args) => git::run(server, args).await,
        Command::Organize(args) => organize::run(server, args).await,
        Command::Share(args) => share::run(server, args).await,
        Command::Upload(args) => upload::run(server, args).await,
        other => Box::pin(in_a_block(server, other)).await,
    }
}

/// The verbs for what runs in a block.
async fn in_a_block(server: Server, command: Command) -> Done {
    match command {
        Command::Give(args) => wheel::give(server, args).await,
        Command::Paste(args) => paste::run(server, args).await,
        Command::Resource(args) => resource::run(server, args).await,
        Command::Resize(args) => wheel::resize(server, args).await,
        Command::Run(args) => Box::pin(wait::run(server, args)).await,
        Command::Search(args) => search::run(server, args).await,
        Command::SendKeys(args) => send_keys::run(server, args).await,
        Command::Show(args) => show::run(server, args).await,
        Command::Signal(args) => wheel::signal(server, args).await,
        Command::Snapshot(args) => snapshot::run(server, args).await,
        Command::Take(args) => wheel::take(server, args).await,
        Command::Wait(args) => Box::pin(wait::wait(server, args)).await,
        other => Box::pin(for_a_person(server, other)).await,
    }
}

/// The verbs that ask a person, tell one, or wait for either.
async fn for_a_person(server: Server, command: Command) -> Done {
    match command {
        Command::Agent(args) => asks::agent(server, args).await,
        Command::Approvals(_) => approvals::list(server).await,
        Command::Approve(args) => approvals::approve(server, args).await,
        Command::Ask(args) => ask::run(server, args).await,
        Command::Chat(args) => chat::run(server, args.action).await,
        Command::Clipboard(args) => clipboard::run(server, args).await,
        Command::Deny(args) => approvals::deny(server, args).await,
        Command::Notify(args) => asks::notify(server, args).await,
        Command::NotifyMode(args) => notices::run(server, args).await,
        Command::Mission(args) => mission::run(server, args).await,
        Command::On(args) => watch::on(server, args).await,
        Command::OpenUrl(args) => open_url::run(server, args).await,
        Command::Seen(args) => look::seen(server, args).await,
        Command::Watch(args) => watch::watch(server, args).await,
        Command::Web(args) => web::run(server, args).await,
        other => to_keep(server, other).await,
    }
}

/// The verbs that keep what is there, and bring it back.
async fn to_keep(server: Server, command: Command) -> Done {
    match command {
        Command::Archive(args) => archive::run(server, args).await,
        Command::Rec(args) => rec::run(server, args).await,
        Command::Restore(args) => restore::run(server, args).await,
        other => Err(no_command(&other)),
    }
}
