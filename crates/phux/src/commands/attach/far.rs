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
use std::sync::{OnceLock, mpsc};
use std::thread::JoinHandle;

use phux_client::attach::{Dial, NoServer};
use phux_client::selector::{self, Selector};
use phux_client_runtime::{Target, Transport, session::Session};
use phux_config::socket::default_socket_path;
use phux_dial::TlsClientIdentity;
use tokio::sync::oneshot;

use super::bridge::Bridge;
use crate::commands::agent::AgentAction;
use crate::commands::json_err::{Refusal, codes};
use crate::commands::{Command, InsertPaneArgs, remote, satellite};
use crate::exit_codes::{EXIT_FAILURE, EXIT_USAGE};

mod by_remote;
mod ends;
mod failed;
mod here;
mod linked;
mod old;
mod targets;
mod ways;

use ends::{Carried, Coming};
pub(crate) use ends::{Ends, leave};
pub(crate) use failed::{failed, not_let_in, why_alone};
pub(crate) use failed::{given_up, last_try};
use failed::{lost, refused};
pub(super) use failed::{none_runs, tried};
use here::is_number;
pub(super) use linked::all_linked;
pub(crate) use linked::linked;
pub(crate) use old::is_old;
pub(crate) use ways::has_started;
#[cfg(test)]
pub(crate) use ways::way_of_test;
pub(crate) use ways::{Takes, asked, asked_at, is_near, is_way};
pub(super) use ways::{WAY_ENV, behind};
use ways::{Way, computer_of};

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
    /// behind. Nothing is started there.
    pub(crate) fn open(computer: &str, takes: Takes, ends: Ends) -> Result<Self, Refusal> {
        Self::dial(computer, takes, ends, NoServer::Say)
    }

    /// [`Self::open`] for a person who wants to be there: when no server runs
    /// on `computer`, and ssh is the way to it, one is started. That is done
    /// once: whoever loses it later finds out that it is gone.
    pub(crate) fn start(computer: &str, takes: Takes, ends: Ends) -> Result<Self, Refusal> {
        Self::dial(computer, takes, ends, NoServer::Start)
    }

    fn dial(
        computer: &str,
        takes: Takes,
        ends: Ends,
        no_server: NoServer,
    ) -> Result<Self, Refusal> {
        if linked(computer).is_none()
            && let Some(entry) = remote::find(computer)
        {
            entry.warn_if_renewal_due();
        }
        let (ready, opened) = mpsc::sync_channel(1);
        let (done, over) = oneshot::channel();
        let name = computer.to_owned();
        let carrier = std::thread::spawn(move || carry(&name, no_server, &ready, over, ends));
        let (socket, through) = opened.recv().unwrap_or_else(|_| {
            Err(refused(
                computer,
                "its connection could not be started",
                EXIT_FAILURE,
            ))
        })?;
        Way {
            socket: socket.clone(),
            computer: computer.to_owned(),
            takes,
            through,
            started: no_server == NoServer::Start,
        }
        .keep();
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

fn carry(
    computer: &str,
    no_server: NoServer,
    ready: &mpsc::SyncSender<Result<(PathBuf, &'static str), Refusal>>,
    over: oneshot::Receiver<()>,
    ends: Ends,
) {
    let Ok(runtime) = crate::commands::build_cli_runtime() else {
        return;
    };
    runtime.block_on(async {
        let (mut bridge, signals) = match dial(computer, no_server, ends).await {
            Ok(opened) => opened,
            Err(refusal) => {
                let _ = ready.send(Err(refusal));
                return;
            }
        };
        let carried = Carried::begins();
        let way = (bridge.socket().to_path_buf(), bridge.through());
        if ready.send(Ok(way)).is_err() {
            return;
        }
        let stopped = tokio::select! {
            ended = bridge.ended() => {
                lost(computer, ended);
                None
            }
            _ = over => None,
            () = Carried::left() => None,
            code = signals.come() => Some(code),
        };
        if let Some(code) = stopped {
            drop(bridge);
            carried.end_all();
            std::process::exit(code);
        }
        bridge.finish().await;
    });
}

async fn dial(
    computer: &str,
    no_server: NoServer,
    ends: Ends,
) -> Result<(Bridge, Coming), Refusal> {
    let refused = |why: String| refused(computer, &why, EXIT_FAILURE);
    let at = target(computer).map_err(|why| {
        let mut unknown = refused(why);
        unknown.err.code = codes::REMOTE_UNRESOLVED;
        unknown
    })?;
    let dial: Dial = at.plan().await.map_err(refused)?;
    let dial = dial.without_a_server(NoServer::Say);
    let first = dial.clone().without_a_server(no_server);
    let first = Box::pin(Session::dial(&first))
        .await
        .map_err(|why| failed(computer, &why.into()))?;
    // Not asked, as in an attach: a verb asks [`is_old`] once it hears nothing.
    // Not while it dials: until there is a socket, a signal just ends this.
    let signals = ends.watch();
    let bridge = Bridge::open(&dial, at.beside_old(), first);
    let bridge = bridge.map_err(|why| failed(computer, &why.into()))?;
    Ok((bridge, signals))
}

/// Where `computer` is reached: through the server here, or as it was added.
pub(crate) fn target(computer: &str) -> Result<Target, String> {
    if let Some(linked) = linked(computer) {
        return Ok(linked);
    }
    let mut target = Target::resolve(computer, None)?;
    // One without a certificate of its own is shown that of the environment.
    if matches!(target.transport, Transport::Quic(_) | Transport::Ws(_))
        && target.client_identity == TlsClientIdentity::None
    {
        target.client_identity =
            phux_dial::tls::client_identity_from_env().map_err(|why| why.to_string())?;
    }
    Ok(target)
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

/// `text` as another computer and the target there. `None` for a target of
/// this computer. Refused when nobody can say which of the two it is.
pub(crate) fn split(text: &str, socket: &Path) -> Result<Option<(String, String)>, Refusal> {
    let Some((computer, there)) = halves(text) else {
        return Ok(None);
    };
    if !is_dialed(&computer)? {
        return Ok(None);
    }
    if !is_number(&there) && here::fits_here(text, &computer, socket)? {
        return Ok(None);
    }
    Ok(Some((computer, there)))
}

/// Whether this side opens the connection to `computer`: it was added, or it
/// is linked and the server here passes connections on. A 1.x server has the
/// panes of a linked one among its own.
pub(crate) fn is_dialed(computer: &str) -> Result<bool, Refusal> {
    if remote::find(computer).is_none() {
        return Ok(linked(computer).is_some());
    }
    let refused = |why: String, remedy: String| {
        Err(Refusal::new(codes::USAGE_ERROR, why, remedy, EXIT_USAGE))
    };
    let machine = match satellite::load_registry() {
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
    match machine {
        None => Ok(true),
        Some(machine) if machine.enabled => {
            warn!("'{computer}' is both a linked and an added computer; the linked one is meant");
            Ok(linked(computer).is_some())
        }
        // A target must not go to another computer when that changes.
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
    as_written(&id.to_string())
}

/// Number `id` where this process's target is, as it is named from here: one
/// on another computer has no number here.
pub(crate) fn from_here(id: u32) -> phux_protocol::ids::ResourceId {
    use phux_protocol::ids::ResourceId;
    asked().map_or_else(
        || ResourceId::local(id),
        |computer| ResourceId::satellite(computer, id),
    )
}

/// `target` as it was written here: a verb gets it without its computer, and
/// without that it means something on this one.
pub(crate) fn as_written(target: &str) -> String {
    asked().map_or_else(
        || target.to_owned(),
        |computer| format!("{computer}/{target}"),
    )
}

/// What an answer or a question about a pane says after it, when the pane is
/// on another computer.
pub(crate) fn on_there() -> String {
    asked().map_or_else(String::new, |computer| format!(" on '{computer}'"))
}

/// Whether it was added, or is reached like one that was.
fn is_known(computer: &str) -> bool {
    remote::find(computer).is_some() || linked(computer).is_some()
}

/// [`by_number_alone`] for the target of this process.
static BY_NUMBER: OnceLock<String> = OnceLock::new();

pub(crate) fn by_number() -> Option<&'static str> {
    BY_NUMBER.get().map(String::as_str)
}

/// What to do about `target`, when it is a name on another computer and the
/// verb takes only numbers from there.
fn by_number_alone(target: &str) -> Option<String> {
    let (computer, there) = halves(target)?;
    (!is_number(&there) && is_known(&computer)).then(|| {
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
    Ok((!computer.contains('/') && is_dialed(computer)?).then_some((computer, path)))
}

/// Open the way to the computer that `command`'s targets are on, and leave
/// the command the targets there. `None` when they are on this computer, or
/// `--socket` or `--remote` says where they are.
pub(crate) fn open(command: &mut Command, socket: Option<&Path>) -> Result<Option<Far>, ExitCode> {
    if socket.is_some() {
        return Ok(None);
    }
    if let Some(far) = by_remote::open(command)? {
        return Ok(Some(far));
    }
    if crate::commands::verb_remote(command).is_some() {
        return Ok(None);
    }
    let ends = match command {
        Command::On(_) => Ends::Never,
        // `rec` then writes its file.
        Command::Watch(_) | Command::Rec(_) => Ends::NotOnInterrupt,
        Command::Forward(args) => Ends::of_forward(args),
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
        // A tile here may show what runs on a linked computer.
        Command::InsertPane(args) if is_shown_here(args) => return Ok(None),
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

fn is_shown_here(args: &InsertPaneArgs) -> bool {
    let is_there = |text| halves(text).is_some_and(|(computer, _)| linked(&computer).is_some());
    is_there(&args.new_pane) && !is_there(&args.target)
}

/// `phux ls BOX` and `phux ls BOX/SESSION`. A session here goes first.
fn by_list(session: &mut Option<String>, socket: &Path) -> Result<Option<Far>, Refusal> {
    let Some(text) = session.as_deref() else {
        return Ok(None);
    };
    let (computer, there) = if !text.contains('/') && is_dialed(text)? {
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

/// Whether what `phux attach` is given names another computer, or may.
pub(crate) fn is_elsewhere(text: &str) -> bool {
    is_known(text) || !matches!(split(text, &default_socket_path()), Ok(None))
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
    if !there.starts_with('@') || !is_dialed(computer)? {
        return Ok(None);
    }
    let (computer, there) = (computer.to_owned(), there.to_owned());
    *pane = there;
    Far::open(&computer, Takes::Targets, ends).map(Some)
}

fn stays_here(target: &str, why: &str, socket: &Path) -> Result<(), Refusal> {
    // Before the hint that a number would do.
    if let Some((computer, _)) = halves(target)
        && is_known(&computer)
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
