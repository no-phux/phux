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

use phux_client::attach::Dial;
use phux_client::selector::{self, Selector};
use phux_client_runtime::{Target, session::Session};
use phux_config::socket::default_socket_path;
use tokio::sync::oneshot;

use super::bridge::{Bridge, Ending};
use crate::commands::agent::AgentAction;
use crate::commands::json_err::{Refusal, codes};
use crate::commands::{Command, remote, satellite};
use crate::exit_codes::{EXIT_FAILURE, EXIT_USAGE};

mod failed;
mod here;
mod targets;

pub(crate) use failed::failed;
use failed::{LOST, refused};

/// A way that is open: its socket, the computer, and what goes over it.
struct Way {
    socket: PathBuf,
    computer: String,
    takes: Takes,
}

static WAYS: Mutex<Vec<Way>> = Mutex::new(Vec::new());

/// What a way is for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Takes {
    /// The command, with its targets.
    Targets,
    /// Only the file that `phux cp` reads. What it says of a pane is of another
    /// computer.
    File,
}

/// The computer that this process's target is on, when it is another one:
/// for a miss to say where it looked.
pub(crate) fn asked() -> Option<String> {
    computer_of(|way| way.takes == Takes::Targets)
}

/// The computer behind `socket`.
pub(crate) fn asked_at(socket: &Path) -> Option<String> {
    computer_of(|way| way.socket == socket)
}

/// Whether what `socket` leads to is on another computer.
pub(crate) fn is_way(socket: &Path) -> bool {
    asked_at(socket).is_some()
}

fn computer_of(is: impl Fn(&Way) -> bool) -> Option<String> {
    WAYS.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .find(|way| is(way))
        .map(|way| way.computer.clone())
}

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
    pub(crate) fn open(computer: &str, takes: Takes, ends: Ends) -> Result<Self, Refusal> {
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
        WAYS.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Way {
                socket: socket.clone(),
                computer: computer.to_owned(),
                takes,
            });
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

/// One of the ways that are carried. A signal ends them all, and the process
/// only after the last has taken its socket away.
struct Carried;

static CARRIED: (Mutex<usize>, Condvar) = (Mutex::new(0), Condvar::new());

impl Carried {
    /// How long the others are waited for.
    const LONGEST: Duration = Duration::from_secs(1);

    fn begins() -> Self {
        *CARRIED.0.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        Self
    }

    fn end_all(self) {
        drop(self);
        let left = CARRIED.0.lock().unwrap_or_else(PoisonError::into_inner);
        let _left = CARRIED
            .1
            .wait_timeout_while(left, Self::LONGEST, |left| *left > 0);
    }
}

impl Drop for Carried {
    fn drop(&mut self) {
        *CARRIED.0.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
        CARRIED.1.notify_all();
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
        let carried = Carried::begins();
        if ready.send(Ok(bridge.socket().to_path_buf())).is_err() {
            return;
        }
        let stopped = tokio::select! {
            ended = bridge.ended() => {
                if let Ending::NeverAttached(why) = ended {
                    *LOST.0.lock().unwrap_or_else(PoisonError::into_inner) =
                        Some((computer.to_owned(), why.to_string()));
                    LOST.1.notify_all();
                }
                None
            }
            _ = over => None,
            code = ends.come() => Some(code),
        };
        if let Some(code) = stopped {
            drop(bridge);
            carried.end_all();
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

/// A target or link that reads as `COMPUTER/` and a pane, tab or session.
pub(crate) fn halves(text: &str) -> Option<(String, String)> {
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
    if !is_number(&there) && here::fits_here(text, &computer, socket)? {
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

/// What to do about `target`, when it is a name on an added computer and the
/// verb takes only numbers from there.
fn by_number_alone(target: &str) -> Option<String> {
    let (computer, there) = halves(target)?;
    (!is_number(&there) && remote::find(&computer).is_some()).then(|| {
        format!(
            "this looks only on this computer; to change something on '{computer}', name the \
             pane by its number: `phux snapshot {target} --json` shows it, {computer}/@N"
        )
    })
}

/// The computer of `HOST:/path` or `HOST:` as `phux cp` and `phux download`
/// take it, and what is after it. `None` for this server and its links.
pub(crate) fn split_path(text: &str) -> Result<Option<(&str, &str)>, Refusal> {
    let Some((computer, path)) = text.split_once(':') else {
        return Ok(None);
    };
    Ok((!computer.contains('/') && is_added(computer)?).then_some((computer, path)))
}

/// Open the way to the computer that `command`'s targets are on, and leave
/// the command the targets there. `None` when they are on this computer, or
/// `--socket` or `--remote` says where they are.
pub(crate) fn open(command: &mut Command, socket: Option<&Path>) -> Result<Option<Far>, ExitCode> {
    if socket.is_some() {
        return Ok(None);
    }
    if let Some(far) = by_remote(command)? {
        return Ok(Some(far));
    }
    if crate::commands::verb_remote(command).is_some() {
        return Ok(None);
    }
    let ends = match command {
        Command::On(_) => Ends::Never,
        // `rec` then writes its file.
        Command::Watch(_) | Command::Rec(_) | Command::Forward(_) => Ends::NotOnInterrupt,
        Command::Agent(args) if matches!(args.action, AgentAction::Log { .. }) => {
            Ends::NotOnInterrupt
        }
        _ => Ends::OnEvery,
    };
    let here = default_socket_path();
    let (far, json) = match command {
        // Two that take something else than a target: `HOST:/path`, `@N:PORT`.
        Command::Download(args) => (by_path(&mut args.source, ends), args.json),
        Command::Forward(args) => (by_port(args.pane.as_mut(), ends), false),
        Command::Ls(args) => (by_list(&mut args.session, &here), args.json.json),
        _ => {
            if let Some((target, why, json)) = targets::only_here(command) {
                return stays_here(target, why, &here)
                    .map(|()| None)
                    .map_err(|refusal| refusal.emit(json));
            }
            let asks = targets::asks(command);
            let (named, json) = targets::of(command);
            (reach(named, asks, &here, ends), json)
        }
    };
    far.map_err(|refusal| refusal.emit(json))
}

/// `--remote BOX`, when ssh is the way to that computer.
fn by_remote(command: &mut Command) -> Result<Option<Far>, ExitCode> {
    // A UI that is shown over the way ends by itself.
    let ends = match command {
        Command::New(args) if !args.json => Ends::Never,
        _ => Ends::OnEvery,
    };
    let Some((remote, json)) = targets::remote(command) else {
        return Ok(None);
    };
    let over_ssh = |name: &String| {
        remote::find(name).is_some_and(|entry| entry.endpoint.starts_with("ssh://"))
    };
    let Some(computer) = remote.take_if(|name| over_ssh(name)) else {
        return Ok(None);
    };
    Far::open(&computer, Takes::Targets, ends)
        .map(Some)
        .map_err(|refusal| refusal.emit(json))
}

/// `phux ls BOX` and `phux ls BOX/SESSION`. A session here goes first.
fn by_list(session: &mut Option<String>, socket: &Path) -> Result<Option<Far>, Refusal> {
    let Some(text) = session.as_deref() else {
        return Ok(None);
    };
    let (computer, there) = if !text.contains('/') && is_added(text)? {
        if here::fits_here(text, text, socket)? {
            return Ok(None);
        }
        (text.to_owned(), None)
    } else if let Some((computer, there)) = split(text, socket)? {
        (computer, Some(there))
    } else {
        return Ok(None);
    };
    *session = there;
    Far::open(&computer, Takes::Targets, Ends::OnEvery).map(Some)
}

/// Whether what `phux attach` is given names an added computer, or may.
#[cfg(feature = "line2")]
pub(crate) fn is_elsewhere(text: &str) -> bool {
    remote::find(text).is_some() || !matches!(split(text, &default_socket_path()), Ok(None))
}

fn by_path(source: &mut String, ends: Ends) -> Result<Option<Far>, Refusal> {
    let Some((computer, path)) = split_path(source)? else {
        return Ok(None);
    };
    let (computer, path) = (computer.to_owned(), path.to_owned());
    *source = path;
    Far::open(&computer, Takes::Targets, ends).map(Some)
}

fn by_port(pane: Option<&mut String>, ends: Ends) -> Result<Option<Far>, Refusal> {
    let Some(pane) = pane else {
        return Ok(None);
    };
    let Some((computer, there)) = pane.split_once('/') else {
        return Ok(None);
    };
    if !there.starts_with('@') || !is_added(computer)? {
        return Ok(None);
    }
    let (computer, there) = (computer.to_owned(), there.to_owned());
    *pane = there;
    Far::open(&computer, Takes::Targets, ends).map(Some)
}

fn stays_here(target: &str, why: &str, socket: &Path) -> Result<(), Refusal> {
    // Before the hint that a number would do.
    if let Some((computer, _)) = halves(target)
        && remote::find(&computer).is_some()
    {
        let _ = BY_NUMBER.set(format!(
            "this looks only on this computer; for one on '{computer}', run it there"
        ));
    }
    match elsewhere(target, Asks::Change, socket)? {
        None => Ok(()),
        Some((computer, _)) => Err(Refusal::new(
            codes::USAGE_ERROR,
            format!("{target} is on '{computer}', and {why}"),
            format!("run it on '{computer}', or name one on this computer"),
            EXIT_USAGE,
        )),
    }
}

/// What a command does with its targets.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Asks {
    /// It only shows what is there, or waits for it.
    Read,
    Change,
}

/// [`split`], save that a name never takes a change to another computer.
fn elsewhere(target: &str, asks: Asks, socket: &Path) -> Result<Option<(String, String)>, Refusal> {
    if asks == Asks::Change && !halves(target).is_some_and(|(_, there)| is_number(&there)) {
        if let Some(hint) = by_number_alone(target) {
            let _ = BY_NUMBER.set(hint);
        }
        return Ok(None);
    }
    split(target, socket)
}

/// [`open`] for `named` alone, which are all on one computer or refused: a
/// pane, its tab and its session belong to one server.
fn reach(
    named: Vec<&mut String>,
    asks: Asks,
    socket: &Path,
    ends: Ends,
) -> Result<Option<Far>, Refusal> {
    let mut there: Option<String> = None;
    let mut plain = Vec::new();
    for target in &named {
        let found = elsewhere(target, asks, socket)?;
        let (computer, rest) = found.map_or((None, String::new()), |(c, rest)| (Some(c), rest));
        if !plain.is_empty() && there != computer {
            let on = there.or(computer).unwrap_or_default();
            return Err(Refusal::new(
                codes::USAGE_ERROR,
                format!(
                    "{} and {target} do not name one computer, and a pane cannot leave its own",
                    named[0]
                ),
                format!("a program goes on where it runs; name both by number, as {on}/@N"),
                EXIT_USAGE,
            ));
        }
        there = computer;
        plain.push(rest);
    }
    let Some(computer) = there else {
        return Ok(None);
    };
    for (target, rest) in named.into_iter().zip(plain) {
        *target = rest;
    }
    Far::open(&computer, Takes::Targets, ends).map(Some)
}

/// `phux target-pipe TARGET...`: [`open`] for another program. One line of
/// JSON says the socket and the targets there, or `null` when they are on
/// this computer. The way is open until standard input ends.
pub(crate) fn pipe(mut named: Vec<String>, asks: Asks) -> ExitCode {
    let here = default_socket_path();
    let far = match reach(named.iter_mut().collect(), asks, &here, Ends::OnEvery) {
        Ok(far) => far,
        Err(refusal) => return refusal.emit(true),
    };
    let way = far.as_ref().map(
        |far| serde_json::json!({ "computer": asked(), "socket": far.socket(), "targets": named }),
    );
    outln!("{}", serde_json::json!(way));
    if far.is_some() {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
    }
    ExitCode::SUCCESS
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
