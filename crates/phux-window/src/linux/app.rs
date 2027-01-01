//! A screen of its own with a program on it, from its start to its end.

use std::future::pending;
use std::io::{Error, Result};
use std::path::Path;
use std::process::Stdio;
use std::rc::Rc;
use std::time::{Duration, Instant};

use phux_core::block::Outcome;
use phux_resource::creator::{Call, CallFailed, Report, Size, Start, Status, Stop, status_line};
use phux_tile::{Order, Said, Voice, failed_at};
use serde_json::json;
use tokio::process::Child;
use tokio::sync::mpsc;

use super::keys::Keyboard;
use super::private::{self, Private};
use super::sway::{Changes, Window};
use super::tree::{Dense, Tree};
use super::wayland::Screen;
use crate::declare::{ENDS_WITH, ENV, OUTPUTS, Options, SIZE};
use crate::methods::{Node, args, failed, says};
use crate::view::{View, WIDEST, until};

const STARTS_WITHIN: Duration = Duration::from_secs(20);
/// A program that only starts another one is gone before that has a window.
const HANDS_OVER_WITHIN: Duration = Duration::from_secs(5);
/// For sway, to take away what it has in the folder of all X11 screens.
const ENDS_WITHIN: Duration = Duration::from_secs(1);

pub(crate) struct App {
    pub(crate) private: Private,
    pub(crate) view: View,
    pub(crate) tree: Rc<Tree>,
    /// The program, until it ended.
    program: Option<Child>,
    /// How it ended, and when.
    ended: Option<(Outcome, Instant)>,
    /// How many windows there are, and whether there ever was one.
    windows: usize,
    had_window: bool,
    name: String,
    status: Status,
    /// When all of it is ended, whatever it does.
    ends: Option<Instant>,
}

/// Live until the end, and say how that was.
pub(crate) async fn lives(
    start: &Start,
    home: &Path,
    socket: &Path,
    voice: &Voice,
    mut told: mpsc::UnboundedReceiver<Order>,
) -> Said {
    let begun = begin(start, home, socket, voice);
    let begun = tokio::time::timeout(STARTS_WITHIN, begun).await;
    let begun = begun.unwrap_or_else(|_| Err(Error::other("its screen does not start")));
    let (mut app, mut changes) = match begun {
        Ok(begun) => begun,
        Err(why) => return failed_at("window", why.to_string()),
    };
    voice.say(Said::Started(Ok(())));
    app.tell_status();
    let outcome = loop {
        if let Some(outcome) = app.is_over() {
            break outcome;
        }
        let leaves = app.leaves();
        let done = tokio::select! {
            gone = app.view.goes_on() => gone,
            heard = changes.next() => match heard {
                Ok(()) => app.windows_changed().await,
                Err(why) => Err(why),
            },
            Some(order) = told.recv() => app.does(order).await,
            outcome = exits(&mut app.program) => {
                app.program = None;
                app.ended = Some((outcome, Instant::now()));
                app.windows_changed().await
            }
            () = until(leaves) => Ok(()),
            () = until(app.ends) => break Outcome::Finished { ok: true },
        };
        if let Err(why) = done {
            tracing::warn!(%why, "a screen is gone");
            break Outcome::Finished {
                ok: app.ends.is_some(),
            };
        }
    };
    app.private.all.end(ENDS_WITHIN).await;
    Said::Over(outcome)
}

async fn begin(start: &Start, home: &Path, socket: &Path, voice: &Voice) -> Result<(App, Changes)> {
    let options: Options = serde_json::from_slice(&start.options.bytes)?;
    private::folder(home)?;
    let mut private = private::start(home).await?;
    let size = fitting(start.size.unwrap_or(SIZE));
    private.sway.resize(&size).await?;
    let changes = private.sway.changes().await?;
    let keyboard = Keyboard::default();
    let screen = Screen::join(&private.wayland, None, &keyboard.keymap()).await?;
    let view = View::of(screen, keyboard, Some(size), OUTPUTS, voice)?;
    let mut to_server = |name: &str, value: String| private.env.push((name.to_owned(), value));
    to_server("PHUX_SOCKET", socket.to_string_lossy().into_owned());
    if let Some(alias) = start.alias {
        to_server("PHUX_TERMINAL_ID", alias.0.to_string());
    }
    if let Some(keys) = &start.ssh_keys {
        to_server("SSH_AUTH_SOCK", keys.to_string_lossy().into_owned());
    }
    let mut program = None;
    if let Some(name) = options.argv.first() {
        let mut command = private::program(&options.argv, &private.env)?;
        command.envs(&options.env).stdin(Stdio::null());
        if let Some(cwd) = options.cwd.as_ref().or(start.hints.directory.as_ref()) {
            command.current_dir(cwd);
        }
        command.stdout(private.log.try_clone()?);
        command.stderr(private.log.try_clone()?);
        let started = private.all.joins(&mut command);
        let broken = |why: Error| Error::other(format!("{name} does not start: {why}"));
        program = Some(started.map_err(broken)?);
    }
    let name = options.argv.first().map(|name| {
        let file = Path::new(name).file_name();
        file.map_or_else(|| name.clone(), |name| name.to_string_lossy().into_owned())
    });
    let mut app = App {
        tree: Rc::new(Tree::new(private.bus.clone())),
        private,
        view,
        program,
        ended: None,
        windows: 0,
        had_window: false,
        name: name.unwrap_or_else(|| "Screen".to_owned()),
        status: Status::default(),
        ends: None,
    };
    app.is_called(&[]);
    Ok((app, changes))
}

fn fitting(size: Size) -> Size {
    Size {
        width: size.width.clamp(1, WIDEST),
        height: size.height.clamp(1, WIDEST),
        ..size
    }
}

async fn exits(program: &mut Option<Child>) -> Outcome {
    let Some(program) = program else {
        return pending().await;
    };
    let code = program.wait().await.ok().and_then(|status| status.code());
    code.map_or(Outcome::Finished { ok: false }, |code| Outcome::Exited {
        code,
    })
}

impl App {
    /// When a program that ended is over though it never had a window.
    fn leaves(&self) -> Option<Instant> {
        let (outcome, at) = self.ended.as_ref()?;
        let waits = !self.had_window && *outcome == Outcome::Exited { code: 0 };
        Some(if waits { *at + HANDS_OVER_WITHIN } else { *at })
    }

    /// Over is a program that ended, once its last window is closed too.
    fn is_over(&self) -> Option<Outcome> {
        let (outcome, _) = self.ended.as_ref()?;
        let is_late = self.leaves().is_some_and(|at| at <= Instant::now());
        (self.windows == 0 && is_late).then(|| outcome.clone())
    }

    async fn windows_changed(&mut self) -> Result<()> {
        let all = self.private.sway.windows().await?;
        self.windows = all.len();
        self.had_window |= !all.is_empty();
        self.is_called(&all);
        self.tell_status();
        Ok(())
    }

    /// It is called what the window in front is called, and else by its program.
    fn is_called(&mut self, all: &[Window]) {
        let front = all
            .iter()
            .find(|window| window.is_focused)
            .or_else(|| all.first());
        let title = front.map_or("", |window| &window.title);
        let title = if title.is_empty() { &self.name } else { title };
        self.status.title = status_line(title);
    }

    fn tell_status(&self) {
        let status = Report::BlockStatus(self.status.clone());
        self.view.voice.say(Said::Report(status));
    }

    async fn does(&mut self, order: Order) -> Result<()> {
        let Some(order) = self.view.does(order).await? else {
            return Ok(());
        };
        match order {
            Order::Size(size) if fitting(size) != self.view.size => {
                self.view.is_sized(fitting(size));
                self.private.sway.resize(&self.view.size).await?;
            }
            Order::Call(request, call) => {
                let done = self.asked(request, &call).await;
                if let Err(failed) = done {
                    self.view.voice.say(Said::Answer(request, Err(failed)));
                }
            }
            Order::Again => self.tell_status(),
            Order::Stop(Stop::Now) => self.ends = Some(Instant::now()),
            Order::Stop(Stop::Ask { within_ms }) => {
                let within = Duration::from_millis(within_ms.into());
                let ends = Instant::now() + within;
                self.ends = Some(self.ends.map_or(ends, |before| before.min(ends)));
                if self.windows == 0 {
                    // Nobody there to be asked.
                    self.ends = Some(Instant::now());
                }
                self.private.sway.close().await?;
            }
            _ => {}
        }
        Ok(())
    }
}

impl App {
    /// Do what `call` names. It knows more than what is on the screen.
    pub(crate) async fn asked(
        &mut self,
        request: u64,
        call: &Call,
    ) -> std::result::Result<(), CallFailed> {
        match call.method.as_str() {
            ENV => {
                let env = self.private.env.iter().cloned();
                let env = env.filter(|(name, _)| !name.starts_with("PHUX_"));
                let env: serde_json::Map<_, _> =
                    env.map(|(name, value)| (name, value.into())).collect();
                says(&self.view.voice, request, &json!({"env": env}));
            }
            "tree" => self.reads(request),
            ENDS_WITH => {
                let named = call
                    .names
                    .ok_or_else(|| failed("no block was authorized"))?;
                self.view.voice.say(Said::With(named.block));
                says(&self.view.voice, request, &json!({}));
            }
            "click" if args::<Node>(call).is_ok() => {
                let Node { node } = args(call)?;
                let windows = self.private.sway.windows().await.map_err(failed)?;
                let pressed = self.tree.press(&node, &windows, self.dense());
                if let Some((x, y)) = pressed.await.map_err(failed)? {
                    self.view.clicks(x, y).await?;
                }
                says(&self.view.voice, request, &json!({}));
            }
            _ => return self.view.asked(request, call).await,
        }
        Ok(())
    }

    const fn dense(&self) -> Dense {
        Dense {
            scale: self.view.scale(),
            every: self.view.every(),
        }
    }

    /// Say what is in the windows. That takes a while, and the film goes on.
    fn reads(&self, request: u64) {
        let (tree, sway) = (Rc::clone(&self.tree), self.private.sway.clone());
        let (voice, dense) = (self.view.voice.clone(), self.dense());
        tokio::task::spawn_local(async move {
            let windows = sway.windows().await.unwrap_or_default();
            match tree.read(&windows, dense).await {
                Ok(tree) => says(&voice, request, &tree),
                Err(why) => {
                    let why = format!("the programs there do not say what they show: {why}");
                    voice.say(Said::Answer(request, Err(failed(why))));
                }
            }
        });
    }
}
