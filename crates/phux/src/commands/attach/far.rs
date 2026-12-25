//! A TARGET on another computer: `box/@2`, `box/work`, `box/work:1.0`.
//!
//! [`open`] is the one place that turns it into a connection: it dials the
//! registered computer and puts a private socket in front of it, and leaves
//! the verb the plain target. The verb then runs as it does on this computer.
//!
//! `box/@2` can only be a pane there. `box/work` can also be a name on this
//! computer, and then it is that one. So a verb that changes something takes
//! only `box/@2` from another computer: with a name, what it does would hang
//! on whether the one here is still there. A linked machine (`[[satellites]]`)
//! goes before an added computer; the server here knows its panes as `box/@2`.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Condvar, Mutex, OnceLock, PoisonError, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

use phux_client::attach::connection::Connection;
use phux_client::attach::{AttachError, Dial};
use phux_client::org;
use phux_client::selector::{self, AgentResolveError, Selector};
use phux_client::state;
use phux_client_runtime::{Target, session::Session};
use phux_config::socket::default_socket_path;
use phux_protocol::wire::frame::OrgFilter;
use tokio::sync::oneshot;

use super::bridge::{Bridge, Ending};
use crate::commands::agent::AgentAction;
use crate::commands::json_err::{Refusal, codes};
use crate::commands::{Command, TagAction, TagArgs, remote, satellite};
use crate::exit_codes::{EXIT_FAILURE, EXIT_USAGE};

/// The computer that this process's target is on, when it is another one.
static ASKED: OnceLock<String> = OnceLock::new();

/// [`ASKED`], for a miss to say where it looked.
pub(crate) fn asked() -> Option<&'static str> {
    ASKED.get().map(String::as_str)
}

/// Why the way there ended before anything came from it. The verb sees only
/// its own connection close, and that a moment earlier.
static LOST: (Mutex<Option<String>>, Condvar) = (Mutex::new(None), Condvar::new());

/// How long [`failed`] waits for [`LOST`].
const WHY_TAKES: Duration = Duration::from_millis(500);

/// A way to another computer, open until it is dropped.
pub(crate) struct Far {
    socket: PathBuf,
    /// Dropped to say that nothing more is sent.
    done: Option<oneshot::Sender<()>>,
    carrier: Option<JoinHandle<()>>,
}

impl Drop for Far {
    fn drop(&mut self) {
        self.done.take();
        if let Some(carrier) = self.carrier.take() {
            let _ = carrier.join();
        }
    }
}

impl Far {
    /// Dial `computer`, and carry what is said on [`Self::socket`] there.
    /// The signals of `ends` end the process here, which leaves no socket
    /// behind.
    pub(crate) fn open(computer: &str, ends: Ends) -> Result<Self, Refusal> {
        let (ready, opened) = mpsc::sync_channel(1);
        let (done, over) = oneshot::channel();
        let name = computer.to_owned();
        let carrier = std::thread::spawn(move || carry(&name, &ready, over, ends));
        let socket = opened.recv().unwrap_or_else(|_| {
            Err(refused(
                computer,
                "its connection could not be started",
                EXIT_FAILURE,
            ))
        })?;
        let _ = ASKED.set(computer.to_owned());
        Ok(Self {
            socket,
            done: Some(done),
            carrier: Some(carrier),
        })
    }

    pub(crate) fn socket(&self) -> &Path {
        &self.socket
    }
}

/// Which signals end the process where the way is carried.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ends {
    OnEvery,
    /// The verb itself sees to Ctrl-C.
    NotOnInterrupt,
    /// The verb sees to every signal.
    Never,
}

impl Ends {
    /// Wait for one, and give the exit code that says which.
    async fn come(self) -> i32 {
        use tokio::signal::unix::{SignalKind, signal};
        let one = async |kind: SignalKind, ends: bool| match signal(kind) {
            Ok(mut signals) if ends => signals.recv().await.map(|()| 128 + kind.as_raw_value()),
            _ => std::future::pending().await,
        };
        let code = tokio::select! {
            code = one(SignalKind::interrupt(), self == Self::OnEvery) => code,
            code = one(SignalKind::terminate(), self != Self::Never) => code,
            code = one(SignalKind::hangup(), self != Self::Never) => code,
        };
        match code {
            Some(code) => code,
            None => std::future::pending().await,
        }
    }
}

fn carry(
    computer: &str,
    ready: &mpsc::SyncSender<Result<PathBuf, Refusal>>,
    over: oneshot::Receiver<()>,
    ends: Ends,
) {
    let Ok(runtime) = crate::commands::build_cli_runtime() else {
        return;
    };
    runtime.block_on(async {
        let mut bridge = match dial(computer).await {
            Ok(bridge) => bridge,
            Err(refusal) => {
                let _ = ready.send(Err(refusal));
                return;
            }
        };
        if ready.send(Ok(bridge.socket().to_path_buf())).is_err() {
            return;
        }
        let stopped = tokio::select! {
            ended = bridge.ended() => {
                if let Ending::NeverAttached(why) = ended {
                    *LOST.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(why.to_string());
                    LOST.1.notify_all();
                }
                None
            }
            _ = over => None,
            code = ends.come() => Some(code),
        };
        if let Some(code) = stopped {
            drop(bridge);
            std::process::exit(code);
        }
        bridge.finish().await;
    });
}

async fn dial(computer: &str) -> Result<Bridge, Refusal> {
    let dial: Dial = async { Target::resolve(computer, None)?.plan().await }
        .await
        .map_err(|why| refused(computer, &why, EXIT_FAILURE))?;
    let first = Box::pin(Session::dial(&dial))
        .await
        .map_err(|why| failed(computer, &why.into()))?;
    Bridge::open(&dial, first).map_err(|why| failed(computer, &why.into()))
}

/// The refusal for a `computer` that did not answer, or no longer does.
pub(crate) fn failed(computer: &str, why: &AttachError) -> Refusal {
    let exit = crate::exit_codes::transport_exit(why);
    let mut why_not = LOST.0.lock().unwrap_or_else(PoisonError::into_inner);
    if asked().is_some() {
        why_not = LOST
            .1
            .wait_timeout_while(why_not, WHY_TAKES, |lost| lost.is_none())
            .unwrap_or_else(PoisonError::into_inner)
            .0;
    }
    let lost = why_not.take();
    drop(why_not);
    refused(computer, &lost.unwrap_or_else(|| why.to_string()), exit)
}

fn refused(computer: &str, why: &str, exit: u8) -> Refusal {
    Refusal::new(
        codes::TRANSPORT,
        format!("the computer '{computer}' is not reached: {why}"),
        format!("`phux attach {computer}` sets the connection up again; `phux host ls` lists it"),
        exit,
    )
}

/// A target or link that reads as `COMPUTER/` and a pane, tab or session.
fn halves(text: &str) -> Option<(String, String)> {
    let plain = selector::parse(text).ok()?.to_string();
    let (computer, there) = plain.split_once('/')?;
    let named = selector::parse(there).ok()?;
    matches!(
        named,
        Selector::ResourceId(_)
            | Selector::SatelliteResourceId { .. }
            | Selector::Session(_)
            | Selector::Group(..)
            | Selector::Pane(..)
    )
    .then(|| (computer.to_owned(), there.to_owned()))
}

/// Whether `there` is a pane's number, which no name on this computer is.
fn is_number(there: &str) -> bool {
    matches!(
        selector::parse(there),
        Ok(Selector::ResourceId(_) | Selector::SatelliteResourceId { .. })
    )
}

/// `text` as an added computer and the target there. `None` for a target of
/// this computer. Refused when nobody can say which of the two it is.
pub(crate) fn split(text: &str, socket: &Path) -> Result<Option<(String, String)>, Refusal> {
    let Some((computer, there)) = halves(text) else {
        return Ok(None);
    };
    if !is_added(&computer)? {
        return Ok(None);
    }
    if !is_number(&there) && fits_here(text, &computer, socket)? {
        return Ok(None);
    }
    Ok(Some((computer, there)))
}

/// Whether `computer` is one that only this side knows. A linked machine of
/// the same name goes first; one that is switched off is refused, because a
/// target must not go to another computer when that changes.
fn is_added(computer: &str) -> Result<bool, Refusal> {
    if remote::find(computer).is_none() {
        return Ok(false);
    }
    let refused = |why: String, remedy: String| {
        Err(Refusal::new(codes::USAGE_ERROR, why, remedy, EXIT_USAGE))
    };
    let linked = match satellite::load_registry() {
        Ok(machines) => machines
            .into_iter()
            .find(|machine| machine.name == computer),
        Err(why) => {
            return refused(
                format!("which computer '{computer}' is cannot be read: {why}"),
                "`phux config check` shows what is wrong".to_owned(),
            );
        }
    };
    match linked {
        None => Ok(true),
        Some(machine) if machine.enabled => {
            warn!("'{computer}' is both a linked and an added computer; the linked one is meant");
            Ok(false)
        }
        Some(_) => refused(
            format!(
                "'{computer}' is a linked computer that is switched off, and an added one has the same name"
            ),
            format!(
                "`phux host enable {computer}` switches it on; or give one of the two another name"
            ),
        ),
    }
}

/// Whether a session, a tab or a label of this computer is called `text`. A
/// server that is there and does not answer has not said no.
fn fits_here(text: &str, computer: &str, socket: &Path) -> Result<bool, Refusal> {
    let looked = crate::commands::build_cli_runtime()
        .map_err(|why| why.to_string())
        .and_then(|rt| rt.block_on(names_here(text, socket)));
    looked.map_err(|why| {
        Refusal::new(
            codes::TRANSPORT,
            format!("'{text}' may be a name on this computer, and its server does not say: {why}"),
            format!("name a pane on '{computer}' by its number, {computer}/@N"),
            EXIT_FAILURE,
        )
    })
}

async fn names_here(text: &str, socket: &Path) -> Result<bool, String> {
    let selector = selector::parse(text).map_err(|why| why.to_string())?;
    let mut conn = match Connection::connect(socket).await {
        Ok(conn) => conn,
        // Nothing runs here, so nothing here has that name.
        Err(why) if why.is_no_server() => return Ok(false),
        Err(why) => return Err(why.to_string()),
    };
    // Also the sessions that nothing runs in.
    let stored = org::fetch(&mut conn, OrgFilter::All, 1)
        .await
        .map_err(|why| why.to_string())?;
    if let Selector::Session(name) | Selector::Group(name, _) | Selector::Pane(name, ..) = &selector
        && stored.session_named(name).is_some()
    {
        return Ok(true);
    }
    let (snapshot, _) = state::get_state_on(&mut conn)
        .await
        .map_err(|why| why.to_string())?
        .into_parts();
    match state::resolve_targets_on(&mut conn, &selector, &snapshot).await {
        Ok(panes) => Ok(!panes.is_empty()),
        Err(AgentResolveError::LayoutUnread { message, .. }) => Err(message),
        // More than one pane has the label.
        Err(_) => Ok(true),
    }
}

/// `id` as the command line takes it here, with the computer that was asked.
pub(crate) fn address(id: &phux_protocol::ids::ResourceId) -> String {
    asked().map_or_else(|| id.to_string(), |computer| format!("{computer}/{id}"))
}

/// What an answer or a question about a pane says after it, when the pane is
/// on another computer.
pub(crate) fn on_there() -> String {
    asked().map_or_else(String::new, |computer| format!(" on '{computer}'"))
}

/// [`by_number_alone`] for the target of this process.
static BY_NUMBER: OnceLock<String> = OnceLock::new();

pub(crate) fn by_number() -> Option<&'static str> {
    BY_NUMBER.get().map(String::as_str)
}

/// What to write in place of `target`, when it is a name on an added computer
/// and the verb takes only numbers from there.
fn by_number_alone(target: &str) -> Option<String> {
    let (computer, there) = halves(target)?;
    (!is_number(&there) && remote::find(&computer).is_some()).then(|| {
        format!(
            "this looks only on this computer; to change something on '{computer}', name the \
             pane by its number: `phux snapshot {target} --json` shows it, {computer}/@N"
        )
    })
}

/// Whether `command` only shows what is there, or waits for it.
const fn only_reads(command: &Command) -> bool {
    use AgentAction as Agent;
    match command {
        Command::Snapshot(_)
        | Command::Wait(_)
        | Command::Watch(_)
        | Command::On(_)
        | Command::Rec(_) => true,
        Command::Tag(args) => matches!(args.action, TagAction::Ls { .. }),
        Command::Agent(args) => matches!(
            args.action,
            Agent::Show { .. } | Agent::Wait { .. } | Agent::Log { .. }
        ),
        _ => false,
    }
}

/// The target of a command that takes one and works on any computer, and
/// whether it answers in JSON.
fn target_of(command: &mut Command) -> Option<(&mut String, bool)> {
    use AgentAction as Agent;
    use Command as C;
    Some(match command {
        C::Snapshot(args) => (args.session.as_mut()?, args.json.json),
        C::Wait(args) => (args.session.as_mut()?, args.json.json),
        C::Watch(args) => (args.session.as_mut()?, args.json.json),
        C::On(args) => (args.target.as_mut()?, false),
        C::SendKeys(args) => (&mut args.target, args.json.json),
        C::Paste(args) => (&mut args.target, args.json.json),
        C::Run(args) => (&mut args.target, args.json.json),
        C::Resize(args) => (&mut args.target, args.json.json),
        C::Kill(args) => (args.target.as_mut()?, args.json),
        C::Rename(args) => (&mut args.target, args.json.json),
        C::Lock(args) => (&mut args.target, args.json.json),
        C::Unlock(args) => (&mut args.target, args.json.json),
        C::Rm(args) => (&mut args.target, args.json),
        C::Relaunch(args) => (&mut args.target, args.json),
        C::Restore(args) => (args.session.as_mut()?, args.json),
        C::Take(args) => (&mut args.target, args.json.json),
        C::Give(args) => (&mut args.target, args.json.json),
        C::Signal(args) => (&mut args.target, args.json.json),
        C::Seen(args) => (&mut args.target, args.json.json),
        C::NotifyMode(args) => (&mut args.target, args.json.json),
        C::Ask(args) => (&mut args.target, args.json.json),
        C::Rec(args) => (args.target.as_mut()?, args.json.json),
        C::Tag(TagArgs { action }) => match action {
            TagAction::Ls { target, json }
            | TagAction::Add { target, json, .. }
            | TagAction::Rm { target, json, .. } => (target, json.json),
        },
        C::Agent(args) => match &mut args.action {
            Agent::Show { target, json } | Agent::Clear { target, json } => {
                (target.as_mut()?, *json)
            }
            Agent::Set { target, flags } => (target.as_mut()?, flags.json),
            Agent::Wait { target, flags } => (target.as_mut()?, flags.json),
            Agent::Prompt { target, flags, .. } => (target, flags.json),
            Agent::SendKeys { target, flags, .. } => (target, flags.json),
            Agent::Answer { target, flags } => (target, flags.json),
            Agent::Log { target, flags } => (target, flags.json),
            _ => return None,
        },
        _ => return None,
    })
}

/// Open the way to the computer that `command`'s target is on, and leave the
/// command the target there. `None` when it is on this computer, or `--socket`
/// or `--remote` says where it is.
pub(crate) fn open(command: &mut Command, socket: Option<&Path>) -> Result<Option<Far>, ExitCode> {
    if socket.is_some() || crate::commands::verb_remote(command).is_some() {
        return Ok(None);
    }
    let ends = match command {
        Command::On(_) => Ends::Never,
        // `rec` then writes its file.
        Command::Watch(_) | Command::Rec(_) => Ends::NotOnInterrupt,
        Command::Agent(args) if matches!(args.action, AgentAction::Log { .. }) => {
            Ends::NotOnInterrupt
        }
        _ => Ends::OnEvery,
    };
    let reads = only_reads(command);
    let Some((target, json)) = target_of(command) else {
        return Ok(None);
    };
    // Without a computer in it, or a name that a write takes only from here.
    if !halves(target).is_some_and(|(_, there)| reads || is_number(&there)) {
        if let Some(hint) = by_number_alone(target) {
            let _ = BY_NUMBER.set(hint);
        }
        return Ok(None);
    }
    let far = split(target, &default_socket_path()).and_then(|found| {
        let Some((computer, there)) = found else {
            return Ok(None);
        };
        *target = there;
        Far::open(&computer, ends).map(Some)
    });
    far.map_err(|refusal| refusal.emit(json))
}

#[cfg(test)]
mod tests {
    use super::halves;

    #[test]
    fn a_computer_goes_before_a_pane_a_tab_or_a_session() {
        for (text, there) in [
            ("box/@2", "@2"),
            ("phux://pane/box/@2", "@2"),
            ("box/work", "work"),
            ("phux://session/box/work", "work"),
            ("box/work:1", "work:1"),
            ("box/work:1.0", "work:1.0"),
            ("box/edge/@2", "edge/@2"),
        ] {
            assert_eq!(
                halves(text),
                Some(("box".to_owned(), there.to_owned())),
                "{text}"
            );
        }
    }

    #[test]
    fn a_plain_target_names_no_computer() {
        for text in ["@2", "work", "work:1.0", "^abcdef", "box/#ci", "."] {
            assert_eq!(halves(text), None, "{text}");
        }
    }
}
