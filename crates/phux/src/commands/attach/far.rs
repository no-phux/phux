//! A TARGET on another computer: `box/@2`, `box/work`, `box/work:1.0`.
//!
//! [`open`] is the one place that turns it into a connection: it dials the
//! registered computer and puts a private socket in front of it, and leaves
//! the verb the plain target. The verb then runs as it does on this computer.
//!
//! What is on this computer goes first: a session whose own name reads like
//! that, then a linked machine (`[[satellites]]`), whose panes the server
//! here already knows as `box/@2`.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Condvar, Mutex, OnceLock, PoisonError, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

use phux_client::attach::{AttachError, Dial};
use phux_client::selector::{self, Selector};
use phux_client_runtime::{Target, session::Session};
use phux_config::socket::default_socket_path;
use tokio::sync::oneshot;

use super::bridge::{Bridge, Ending};
use crate::commands::agent::AgentAction;
use crate::commands::json_err::{Refusal, codes};
use crate::commands::{Command, TagAction, TagArgs, remote, satellite};
use crate::exit_codes::EXIT_FAILURE;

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
    /// With `interruptible` Ctrl-C ends the process here, which leaves no
    /// socket behind; without, the caller sees to Ctrl-C.
    pub(crate) fn open(computer: &str, interruptible: bool) -> Result<Self, Refusal> {
        let (ready, opened) = mpsc::sync_channel(1);
        let (done, over) = oneshot::channel();
        let name = computer.to_owned();
        let carrier = std::thread::spawn(move || carry(&name, &ready, over, interruptible));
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

fn carry(
    computer: &str,
    ready: &mpsc::SyncSender<Result<PathBuf, Refusal>>,
    over: oneshot::Receiver<()>,
    interruptible: bool,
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
        let interrupted = tokio::select! {
            ended = bridge.ended() => {
                if let Ending::NeverAttached(why) = ended {
                    *LOST.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(why.to_string());
                    LOST.1.notify_all();
                }
                false
            }
            _ = over => false,
            pressed = tokio::signal::ctrl_c(), if interruptible => pressed.is_ok(),
        };
        if interrupted {
            drop(bridge);
            std::process::exit(130);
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

/// `text` as a registered computer and the target there. `None` for a target
/// of this computer.
pub(crate) fn split(text: &str, socket: &Path) -> Option<(String, String)> {
    let (computer, there) = halves(text)?;
    remote::find(&computer)?;
    let linked = satellite::load_registry()
        .unwrap_or_default()
        .iter()
        .any(|machine| machine.enabled && machine.name == computer);
    if linked {
        warn!(
            "'{computer}' is both a linked and a registered computer; {text} is on the linked one"
        );
        return None;
    }
    if let Ok(Selector::Session(name) | Selector::Group(name, _) | Selector::Pane(name, ..)) =
        selector::parse(text)
        && has_session(socket, &name)
    {
        return None;
    }
    Some((computer, there))
}

fn has_session(socket: &Path, name: &str) -> bool {
    crate::commands::build_cli_runtime()
        .ok()
        .and_then(|rt| rt.block_on(phux_client::state::get_state(socket)).ok())
        .is_some_and(|view| view.snapshot().sessions.iter().any(|s| s.name == name))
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
    // These four end on Ctrl-C by themselves, and `rec` then writes its file.
    let interruptible = !matches!(
        command,
        Command::Watch(_) | Command::On(_) | Command::Rec(_)
    ) && !matches!(command, Command::Agent(args) if matches!(args.action, AgentAction::Log { .. }));
    let Some((target, json)) = target_of(command) else {
        return Ok(None);
    };
    if !target.contains('/') {
        return Ok(None);
    }
    let Some((computer, there)) = split(target, &default_socket_path()) else {
        return Ok(None);
    };
    *target = there;
    Far::open(&computer, interruptible)
        .map(Some)
        .map_err(|refusal| refusal.emit(json))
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
