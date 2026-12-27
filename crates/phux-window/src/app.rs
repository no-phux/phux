//! A screen of its own with a program on it, from its start to its end.

use std::future::pending;
use std::io::{Error, Result};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::rc::Rc;
use std::time::{Duration, Instant};

use phux_core::block::{Opaque, Outcome};
use phux_protocol::input::InputEvent;
use phux_protocol::input::mouse::{MouseAction, MouseButton, MouseEvent};
use phux_resource::creator::{
    CallFailed, Report, Size, SizeUnit, Start, Status, Stop, status_line,
};
use phux_tile::{Hands, Kind, Order, Outlet, Said, Voice, failed_at, tidy};
use serde_json::Value;
use tokio::process::Child;
use tokio::sync::mpsc;

use crate::declare::{Options, PICTURE, PNG, declaration};
use crate::keys::Keyboard;
use crate::private::{self, Private};
use crate::sway::{Changes, Window};
use crate::tree::Tree;
use crate::wayland::{Screen, Taken, Why};

/// How large it is until somebody shows it.
const SIZE: Size = Size {
    width: 1280,
    height: 800,
    unit: SizeUnit::Pixels,
    cell: None,
    scale: None,
};
/// No screen is larger.
const WIDEST: u32 = 8192;
/// Two pictures are this far apart at least: 30 a second.
const APART: Duration = Duration::from_millis(33);
const STARTS_WITHIN: Duration = Duration::from_secs(20);
/// A program that only starts another one is gone before that has a window.
const HANDS_OVER_WITHIN: Duration = Duration::from_secs(5);

/// Hold the programs with windows of the server at `socket` until none is left.
/// If another program does that already, there is nothing to do.
///
/// # Errors
///
/// It cannot keep its files beside the socket, or the server says no.
pub async fn run(socket: &Path) -> std::result::Result<(), String> {
    let socket = socket.to_owned();
    phux_tile::run(&socket.clone(), Windows { socket }).await
}

struct Windows {
    socket: PathBuf,
}

impl Kind for Windows {
    const FOLDER: &'static str = "windows";

    fn declaration(&self) -> Value {
        declaration()
    }

    fn begin(
        &self,
        start: Start,
        home: PathBuf,
        voice: Voice,
        told: mpsc::UnboundedReceiver<Order>,
    ) {
        let socket = self.socket.clone();
        tokio::task::spawn_local(async move {
            let said = lives(&start, &home, &socket, &voice, told).await;
            tidy(&home).await;
            voice.say(said);
        });
    }
}

/// A picture that is ready, and whether it is one of the film.
type Drawn = (Why, Result<Vec<u8>>);

pub(crate) struct App {
    pub(crate) private: Private,
    pub(crate) screen: Screen,
    pub(crate) keyboard: Keyboard,
    pub(crate) tree: Rc<Tree>,
    pub(crate) size: Size,
    pub(crate) voice: Voice,
    /// The program, until it ended.
    program: Option<Child>,
    /// How it ended, and when.
    ended: Option<(Outcome, Instant)>,
    /// How many windows there are, and whether there ever was one.
    windows: usize,
    had_window: bool,
    name: String,
    status: Status,
    hands: Hands,
    outlet: Outlet,
    /// The next picture is due though nothing changed.
    is_new: bool,
    is_drawing: bool,
    shot: Instant,
    draws: mpsc::UnboundedSender<Drawn>,
    /// Who waits for a picture of now.
    looks: Vec<u64>,
    /// When all of it is ended, whatever it does.
    ends: Option<Instant>,
}

/// Live until the end, and say how that was.
async fn lives(
    start: &Start,
    home: &Path,
    socket: &Path,
    voice: &Voice,
    mut told: mpsc::UnboundedReceiver<Order>,
) -> Said {
    let (draws, mut pictures) = mpsc::unbounded_channel();
    let begun = begin(start, home, socket, voice, draws);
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
        app.films();
        let (due, leaves) = (app.due(), app.leaves());
        let done = tokio::select! {
            taken = app.screen.next() => taken.map(|taken| app.took(taken)),
            heard = changes.next() => match heard {
                Ok(()) => app.windows_changed().await,
                Err(why) => Err(why),
            },
            Some((why, picture)) = pictures.recv() => app.drew(why, picture),
            Some(order) = told.recv() => app.does(order).await,
            outcome = exits(&mut app.program) => {
                app.program = None;
                app.ended = Some((outcome, Instant::now()));
                app.windows_changed().await
            }
            () = until(due) => Ok(()),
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
    app.private.all.wait(Duration::ZERO).await;
    Said::Over(outcome)
}

async fn begin(
    start: &Start,
    home: &Path,
    socket: &Path,
    voice: &Voice,
    draws: mpsc::UnboundedSender<Drawn>,
) -> Result<(App, Changes)> {
    let options: Options = serde_json::from_slice(&start.options.bytes)?;
    private::folder(home)?;
    let mut private = private::start(home).await?;
    let size = fitting(start.size.unwrap_or(SIZE));
    private.sway.resize(&size).await?;
    let changes = private.sway.changes().await?;
    let keyboard = Keyboard::default();
    let screen = Screen::join(&private.wayland, &keyboard.keymap()).await?;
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
        screen,
        keyboard,
        size,
        voice: voice.clone(),
        program,
        ended: None,
        windows: 0,
        had_window: false,
        name: name.unwrap_or_else(|| "Screen".to_owned()),
        status: Status::default(),
        hands: Hands::default(),
        outlet: Outlet::new(PICTURE, PNG).ok_or_else(|| Error::other("no output"))?,
        is_new: true,
        is_drawing: false,
        shot: Instant::now(),
        draws,
        looks: Vec::new(),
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

async fn until(due: Option<Instant>) {
    match due {
        Some(due) => tokio::time::sleep_until(due.into()).await,
        None => pending().await,
    }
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
        self.voice.say(Said::Report(status));
    }

    /// Whether the server would take a picture of the film.
    const fn wants(&self) -> bool {
        self.outlet.is_watched() && !self.outlet.is_busy() && !self.is_drawing
    }

    fn due(&self) -> Option<Instant> {
        let at = self.shot + APART;
        (self.wants() && at > Instant::now()).then_some(at)
    }

    /// Have the next picture of the film taken: at once when somebody new
    /// looks, and else as soon as something changes.
    fn films(&mut self) {
        let filmed = if !self.outlet.is_watched() {
            self.screen.cut()
        } else if self.wants() && self.shot + APART <= Instant::now() {
            let is_new = std::mem::take(&mut self.is_new);
            let cut = if is_new { self.screen.cut() } else { Ok(()) };
            cut.and_then(|()| self.screen.shoot(Why::Film, !is_new))
        } else {
            Ok(())
        };
        if let Err(why) = filmed {
            tracing::warn!(%why, "a screen is not filmed");
        }
    }

    fn took(&mut self, (why, shot): Taken) {
        let Some(shot) = shot else {
            // It had another size by then.
            self.is_new |= why == Why::Film;
            self.shot = Instant::now();
            if why == Why::Look && self.screen.shoot(why, false).is_err() {
                self.drew(why, Err(Error::other("its screen is gone"))).ok();
            }
            return;
        };
        if why == Why::Film {
            self.is_drawing = true;
            self.shot = Instant::now();
        }
        let draws = self.draws.clone();
        tokio::task::spawn_blocking(move || draws.send((why, shot.png())));
    }

    fn drew(&mut self, why: Why, picture: Result<Vec<u8>>) -> Result<()> {
        if why == Why::Look {
            for request in std::mem::take(&mut self.looks) {
                self.answer(request, picture.as_ref().map(|png| (PNG, png.clone())));
            }
            return Ok(());
        }
        self.is_drawing = false;
        self.outlet.draw(picture?.into());
        self.outlet.show(self.size, &self.voice);
        Ok(())
    }

    /// Answer a method, in this format.
    pub(crate) fn answer<E: ToString>(
        &self,
        request: u64,
        said: std::result::Result<(&str, Vec<u8>), E>,
    ) {
        let said = said.map(|(format, bytes)| Opaque {
            format: format.into(),
            bytes: bytes.into(),
        });
        let failed = |why: E| CallFailed::Failed {
            why: why.to_string(),
        };
        self.voice.say(Said::Answer(request, said.map_err(failed)));
    }

    async fn does(&mut self, order: Order) -> Result<()> {
        self.is_new |= self.outlet.hears(&order);
        match order {
            Order::Input(input) => {
                if let Some(event) = self.hands.takes(&input, &self.voice) {
                    self.carry_out(event)?;
                }
            }
            Order::Size(size) if fitting(size) != self.size => {
                self.size = fitting(size);
                self.is_new = true;
                self.private.sway.resize(&self.size).await?;
            }
            Order::Call(request, call) if call.method.as_str() == "look" => {
                self.looks.push(request);
                self.screen.shoot(Why::Look, false)?;
            }
            Order::Call(request, call) => {
                let done = self.asked(request, &call).await;
                if let Err(failed) = done {
                    self.voice.say(Said::Answer(request, Err(failed)));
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
            Order::Size(_) | Order::Watched(..) | Order::Taken(_) => {}
        }
        Ok(())
    }

    fn carry_out(&mut self, event: InputEvent) -> Result<()> {
        match event {
            InputEvent::Key(key) => self.screen.acts(&self.keyboard.did(&key)),
            InputEvent::Mouse(mouse) => self.points(&mouse),
            InputEvent::Paste(paste) => {
                self.pastes(String::from_utf8_lossy(&paste.data).into_owned())
            }
            // Whoever left with a key held lets go of it nowhere.
            InputEvent::Focus(_) => self.screen.acts(&self.keyboard.rest()),
            // What a later phux may send.
            _ => Ok(()),
        }
    }

    pub(crate) fn pastes(&self, text: String) -> Result<()> {
        self.screen.copies(text)?;
        self.screen.acts(&Keyboard::chord('v'))
    }

    const fn sides(&self) -> (u32, u32) {
        (self.size.width, self.size.height)
    }

    /// Put the pointer at this place of the picture.
    pub(crate) fn at(&self, x: f64, y: f64) -> Result<()> {
        // A place outside is the nearest one inside.
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "it is no less than zero and no more than a screen is wide"
        )]
        let pixel = |at: f64| at.clamp(0.0, f64::from(WIDEST)) as u32;
        self.screen.points((pixel(x), pixel(y)), self.sides())
    }

    fn points(&self, event: &MouseEvent) -> Result<()> {
        self.at(event.x, event.y)?;
        // A terminal's wheel is four buttons.
        let turn = match event.button {
            MouseButton::Four => Some((false, -1)),
            MouseButton::Five => Some((false, 1)),
            MouseButton::Six => Some((true, -1)),
            MouseButton::Seven => Some((true, 1)),
            _ => None,
        };
        if event.action == MouseAction::Motion {
            return Ok(());
        }
        let is_down = event.action == MouseAction::Press;
        if let Some((is_level, by)) = turn {
            return if is_down {
                self.screen.notch(is_level, by)
            } else {
                Ok(())
            };
        }
        let number = match event.button {
            MouseButton::Left => 0,
            MouseButton::Right => 1,
            MouseButton::Middle => 2,
            MouseButton::Eight => 3,
            MouseButton::Nine => 4,
            _ => return Ok(()),
        };
        self.screen.acts(&[Keyboard::holds(event.mods)])?;
        self.screen.button(number, is_down)
    }
}
