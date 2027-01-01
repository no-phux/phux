//! A screen that is seen and used in a tile: its film, and what is done on it.

use std::future::pending;
use std::io::{Error, Result};
use std::time::{Duration, Instant};

use phux_core::block::Opaque;
use phux_protocol::input::InputEvent;
use phux_protocol::input::key::ModSet;
use phux_protocol::input::mouse::{MouseAction, MouseButton, MouseEvent};
use phux_resource::creator::{CallFailed, Report, Size, Status};
use phux_tile::{Hands, Order, Outlet, Said, Voice};
use tokio::sync::mpsc;

use crate::declare::{LOOK, PNG, SIZE};
#[cfg(target_os = "linux")]
use crate::linux::{
    keys::Keyboard,
    wayland::{Screen, Taken, Why, nothing},
};
#[cfg(target_os = "macos")]
use crate::mac::{
    keys::Keyboard,
    screen::{Screen, Taken, Why, nothing},
};

/// No screen is larger.
pub(crate) const WIDEST: u32 = 8192;
/// Two pictures are this far apart at least: 30 a second.
const APART: Duration = Duration::from_millis(33);
/// Whoever asked is told that there is no picture after this long without one,
/// and then it is tried only now and then: a screen may be asleep.
const GIVES_UP: Duration = Duration::from_secs(2);
const TRIES_EVERY: Duration = Duration::from_secs(1);
/// And after this long without a word: Hyprland says nothing of a monitor that
/// is off until it is on again.
const SILENT: Duration = Duration::from_secs(5);
/// How long a button or a key is down at least: a game looks at them some 35
/// times a second, and never sees one that comes up at once.
pub(crate) const TAP: Duration = Duration::from_millis(40);

/// A picture that is ready.
struct Drawn {
    why: Why,
    /// Who asked for it.
    asked: Vec<u64>,
    /// It has one pixel of so many, and what it is in each of `formats`.
    picture: Result<(u32, Vec<Vec<u8>>)>,
    formats: Vec<&'static str>,
}

pub(crate) struct View {
    pub(crate) screen: Screen,
    pub(crate) keyboard: Keyboard,
    pub(crate) size: Size,
    pub(crate) voice: Voice,
    /// What is said of one that somebody sits at. Its note is why there is no
    /// picture.
    pub(crate) status: Status,
    /// It is one that somebody sits at. Its size is what it is, and not what
    /// whoever looks at it asks for.
    is_theirs: bool,
    /// The newest picture has one pixel of so many, in both directions.
    every: u32,
    hands: Hands,
    /// The buttons of the mouse that are held.
    held: Vec<(u32, Instant)>,
    outlets: Vec<(&'static str, Outlet)>,
    /// The next picture is due though nothing changed.
    is_new: bool,
    is_drawing: bool,
    shot: Instant,
    /// Since when there is nothing to take a picture of.
    dark: Option<Instant>,
    draws: mpsc::UnboundedSender<Drawn>,
    pictures: mpsc::UnboundedReceiver<Drawn>,
    /// Who waits for a picture of now.
    looks: Vec<u64>,
    /// When to try again, if there was none for them.
    looks_at: Option<Instant>,
    /// Until when they wait.
    looks_until: Option<Instant>,
}

pub(crate) async fn until(due: Option<Instant>) {
    match due {
        Some(due) => tokio::time::sleep_until(due.into()).await,
        None => pending().await,
    }
}

impl View {
    /// This screen has `size` from here on, or its own, and is given as
    /// `outputs`.
    pub(crate) fn of(
        screen: Screen,
        keyboard: Keyboard,
        size: Option<Size>,
        outputs: &[(&'static str, &'static str)],
        voice: &Voice,
    ) -> Result<Self> {
        let outlet = |&(name, format)| Some((format, Outlet::new(name, format)?));
        let outlets: Option<Vec<_>> = outputs.iter().map(outlet).collect();
        let (draws, pictures) = mpsc::unbounded_channel();
        Ok(Self {
            screen,
            keyboard,
            size: size.unwrap_or(SIZE),
            voice: voice.clone(),
            status: Status::default(),
            is_theirs: size.is_none(),
            every: 1,
            hands: Hands::default(),
            held: Vec::new(),
            outlets: outlets.ok_or_else(|| Error::other("no output"))?,
            is_new: true,
            is_drawing: false,
            shot: Instant::now(),
            dark: None,
            draws,
            pictures,
            looks: Vec::new(),
            looks_at: None,
            looks_until: None,
        })
    }

    /// Go on with the film. An error: the screen is gone. Being left half way
    /// loses nothing.
    pub(crate) async fn goes_on(&mut self) -> Result<()> {
        loop {
            self.films()?;
            let due = self.due();
            tokio::select! {
                taken = self.screen.next() => self.took(taken?),
                Some(drawn) = self.pictures.recv() => self.drew(drawn)?,
                () = until(due) => {}
            }
        }
    }

    /// It has this size from now on.
    #[cfg(target_os = "linux")]
    pub(crate) const fn is_sized(&mut self, size: Size) {
        self.size = size;
        self.every = 1;
        self.is_new = true;
    }

    /// Do what everything that is seen can do. What it is not for comes back.
    pub(crate) async fn does(&mut self, order: Order) -> Result<Option<Order>> {
        for (_, outlet) in &mut self.outlets {
            self.is_new |= outlet.hears(&order);
        }
        match order {
            Order::Input(input) => {
                if let Some(event) = self.hands.takes(&input, &self.voice) {
                    self.carry_out(event).await?;
                }
                Ok(None)
            }
            Order::Call(request, call) if call.method.as_str() == LOOK => {
                self.looks.push(request);
                self.looks_until
                    .get_or_insert_with(|| Instant::now() + SILENT);
                self.screen.shoot(Why::Look, false)?;
                Ok(None)
            }
            Order::Watched(_, false) => {
                if !self.is_watched() {
                    self.lets_go()?;
                }
                Ok(Some(order))
            }
            order => Ok(Some(order)),
        }
    }

    /// Whoever held a key or a button here cannot let go of it any more.
    pub(crate) fn lets_go(&mut self) -> Result<()> {
        for (button, _) in std::mem::take(&mut self.held) {
            self.screen.button(button, false)?;
        }
        if self.keyboard.is_held() {
            self.screen.acts(&self.keyboard.rest())?;
        }
        Ok(())
    }

    /// Whether somebody looks at the film.
    pub(crate) fn is_watched(&self) -> bool {
        self.outlets.iter().any(|(_, one)| one.is_watched())
    }

    /// Whether the server would take a picture of the film.
    fn wants(&self) -> bool {
        let is_busy = self.outlets.iter().any(|(_, one)| one.is_busy());
        self.is_watched() && !is_busy && !self.is_drawing
    }

    /// When the next picture may be taken.
    fn next_at(&self) -> Instant {
        let is_long = self.dark.is_some_and(|since| since.elapsed() >= GIVES_UP);
        self.shot + if is_long { TRIES_EVERY } else { APART }
    }

    fn due(&self) -> Option<Instant> {
        let film = self.wants().then(|| self.next_at());
        let now = Instant::now();
        let looks = self.looks_at.into_iter().chain(self.looks_until);
        film.into_iter().chain(looks).filter(|at| *at > now).min()
    }

    /// Have the next picture of the film taken: at once when somebody new
    /// looks, and else as soon as something changes.
    fn films(&mut self) -> Result<()> {
        let is_due = |at: Instant| at <= Instant::now();
        if self.looks_at.take_if(|at| is_due(*at)).is_some() {
            self.screen.shoot(Why::Look, false)?;
        }
        if self.looks_until.is_some_and(is_due) {
            self.shows_nothing();
        }
        if !self.is_watched() {
            self.screen.rests()
        } else if self.wants() && is_due(self.next_at()) {
            let is_new = std::mem::take(&mut self.is_new);
            let cut = if is_new { self.screen.cut() } else { Ok(()) };
            cut.and_then(|()| self.screen.shoot(Why::Film, !is_new))
        } else {
            Ok(())
        }
    }

    fn took(&mut self, (why, shot): Taken) {
        let Some(shot) = shot else {
            // It had another size by then, or shows nothing.
            self.is_new |= why == Why::Film;
            self.shot = Instant::now();
            let since = *self.dark.get_or_insert(self.shot);
            if since.elapsed() >= GIVES_UP {
                self.shows_nothing();
                if self.is_theirs {
                    self.notes(Some(nothing()));
                }
            }
            if !self.looks.is_empty() {
                self.looks_at = Some(self.next_at());
            }
            return;
        };
        self.dark = None;
        self.notes(None);
        if self.is_theirs && (self.size.width, self.size.height) != (shot.width, shot.height) {
            (self.size.width, self.size.height) = (shot.width, shot.height);
            self.every = 1;
        }
        if why == Why::Film {
            self.is_drawing = true;
            self.shot = Instant::now();
        }
        let asked = match why {
            Why::Look => self.lookers(),
            Why::Film => Vec::new(),
        };
        // While somebody looks it does not grow again: a click must not land
        // elsewhere because the next picture is another size.
        let every = if self.is_watched() { self.every } else { 1 };
        let formats: Vec<_> = match why {
            Why::Look => vec![PNG],
            Why::Film => {
                let watched = self.outlets.iter().filter(|(_, one)| one.is_watched());
                watched.map(|(format, _)| *format).collect()
            }
        };
        let draws = self.draws.clone();
        tokio::task::spawn_blocking(move || {
            let picture = shot.files(&formats, every);
            draws.send(Drawn {
                why,
                asked,
                picture,
                formats,
            })
        });
    }

    /// Say what is known of it.
    pub(crate) fn tells(&self) {
        let status = Report::BlockStatus(self.status.clone());
        self.voice.say(Said::Report(status));
    }

    fn notes(&mut self, note: Option<&str>) {
        if self.status.note.as_deref() != note {
            self.status.note = note.map(str::to_owned);
            self.tells();
        }
    }

    /// Who waits for a picture, and waits no longer.
    fn lookers(&mut self) -> Vec<u64> {
        self.looks_until = None;
        std::mem::take(&mut self.looks)
    }

    fn shows_nothing(&mut self) {
        let asked = self.lookers();
        self.answers(asked, &Err(Error::other("it shows nothing now")));
    }

    fn drew(&mut self, drawn: Drawn) -> Result<()> {
        let files = drawn.picture.map(|(every, files)| {
            self.every = every;
            files
        });
        if drawn.why == Why::Look {
            self.answers(drawn.asked, &files.map(|files| files.concat()));
            return Ok(());
        }
        self.is_drawing = false;
        for (file, format) in files?.into_iter().zip(drawn.formats) {
            let mut outlets = self.outlets.iter_mut();
            if let Some((_, outlet)) = outlets.find(|(of, _)| *of == format) {
                outlet.draw(file.into());
                outlet.show(self.size, &self.voice);
            }
        }
        Ok(())
    }

    fn answers(&self, asked: Vec<u64>, picture: &Result<Vec<u8>>) {
        for request in asked {
            let answer = match picture {
                Ok(png) => Ok(Opaque {
                    format: PNG.into(),
                    bytes: png.clone().into(),
                }),
                Err(why) => Err(CallFailed::Failed {
                    why: why.to_string(),
                }),
            };
            self.voice.say(Said::Answer(request, answer));
        }
    }

    async fn carry_out(&mut self, event: InputEvent) -> Result<()> {
        match event {
            InputEvent::Key(key) => {
                let mut acts = self.keyboard.did(&key);
                if self.is_theirs {
                    // Their screen repeats a key that is held, and not every
                    // viewer says that it came up.
                    acts.extend(self.keyboard.rest());
                }
                self.screen.acts(&acts)
            }
            InputEvent::Mouse(mouse) => self.points(&mouse).await,
            InputEvent::Paste(paste) => {
                self.pastes(String::from_utf8_lossy(&paste.data).into_owned())
            }
            InputEvent::Focus(_) => self.lets_go(),
            // What a later phux may send.
            _ => Ok(()),
        }
    }

    pub(crate) fn pastes(&self, text: String) -> Result<()> {
        self.screen.copies(text)?;
        self.screen.acts(&Keyboard::chord('v'))
    }

    /// The width and height of the newest picture.
    pub(crate) const fn sides(&self) -> (u32, u32) {
        let (width, height) = (self.size.width, self.size.height);
        (width.div_ceil(self.every), height.div_ceil(self.every))
    }

    /// The newest picture has one pixel of so many.
    #[cfg(target_os = "linux")]
    pub(crate) const fn every(&self) -> u32 {
        self.every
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

    async fn points(&mut self, event: &MouseEvent) -> Result<()> {
        // Whoever held a button has left: it comes up where the pointer is now.
        let is_outside = event.action == MouseAction::Release && event.x < 0.0;
        if !is_outside {
            self.at(event.x, event.y)?;
        }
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
        // A viewer may send a whole click at once.
        if let Some(at) = self.held.iter().position(|(held, _)| *held == number) {
            let (_, since) = self.held.remove(at);
            tokio::time::sleep(TAP.saturating_sub(since.elapsed())).await;
        }
        self.screen.acts(&[Keyboard::holds(event.mods)])?;
        self.screen.button(number, is_down)?;
        if is_down {
            self.held.push((number, Instant::now()));
            return Ok(());
        }
        self.screen.acts(&[Keyboard::holds(ModSet::empty())])
    }
}
