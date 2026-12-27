//! A screen that is seen and used in a tile: its film, and what is done on it.

use std::future::pending;
use std::io::{Error, Result};
use std::time::{Duration, Instant};

use phux_core::block::Opaque;
use phux_protocol::input::InputEvent;
use phux_protocol::input::mouse::{MouseAction, MouseButton, MouseEvent};
use phux_resource::creator::{CallFailed, Size};
use phux_tile::{Hands, Order, Outlet, Said, Voice};
use tokio::sync::mpsc;

use crate::declare::{PICTURE, PNG, SIZE};
#[cfg(target_os = "linux")]
use crate::linux::{
    keys::Keyboard,
    wayland::{Screen, Taken, Why},
};
#[cfg(target_os = "macos")]
use crate::mac::{
    keys::Keyboard,
    screen::{Screen, Taken, Why},
};

/// No screen is larger.
pub(crate) const WIDEST: u32 = 8192;
/// Two pictures are this far apart at least: 30 a second.
const APART: Duration = Duration::from_millis(33);

/// A picture that is ready, and whether it is one of the film.
type Drawn = (Why, Result<Vec<u8>>);

pub(crate) struct View {
    pub(crate) screen: Screen,
    pub(crate) keyboard: Keyboard,
    pub(crate) size: Size,
    pub(crate) voice: Voice,
    /// Its size is what it is, and not what whoever looks at it asks for.
    is_as_drawn: bool,
    hands: Hands,
    outlet: Outlet,
    /// The next picture is due though nothing changed.
    is_new: bool,
    is_drawing: bool,
    shot: Instant,
    draws: mpsc::UnboundedSender<Drawn>,
    pictures: mpsc::UnboundedReceiver<Drawn>,
    /// Who waits for a picture of now.
    looks: Vec<u64>,
}

pub(crate) async fn until(due: Option<Instant>) {
    match due {
        Some(due) => tokio::time::sleep_until(due.into()).await,
        None => pending().await,
    }
}

impl View {
    /// This screen has `size` from here on, or its own.
    pub(crate) fn of(
        screen: Screen,
        keyboard: Keyboard,
        size: Option<Size>,
        voice: &Voice,
    ) -> Result<Self> {
        let (draws, pictures) = mpsc::unbounded_channel();
        Ok(Self {
            screen,
            keyboard,
            size: size.unwrap_or(SIZE),
            voice: voice.clone(),
            is_as_drawn: size.is_none(),
            hands: Hands::default(),
            outlet: Outlet::new(PICTURE, PNG).ok_or_else(|| Error::other("no output"))?,
            is_new: true,
            is_drawing: false,
            shot: Instant::now(),
            draws,
            pictures,
            looks: Vec::new(),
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
                Some((why, picture)) = self.pictures.recv() => self.drew(why, picture)?,
                () = until(due) => {}
            }
        }
    }

    /// It has this size from now on.
    #[cfg(target_os = "linux")]
    pub(crate) const fn is_sized(&mut self, size: Size) {
        self.size = size;
        self.is_new = true;
    }

    /// Do what everything that is seen can do. What it is not for comes back.
    pub(crate) fn does(&mut self, order: Order) -> Result<Option<Order>> {
        self.is_new |= self.outlet.hears(&order);
        match order {
            Order::Input(input) => {
                if let Some(event) = self.hands.takes(&input, &self.voice) {
                    self.carry_out(event)?;
                }
                Ok(None)
            }
            Order::Call(request, call) if call.method.as_str() == "look" => {
                self.looks.push(request);
                self.screen.shoot(Why::Look, false)?;
                Ok(None)
            }
            order => Ok(Some(order)),
        }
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
    fn films(&mut self) -> Result<()> {
        if !self.outlet.is_watched() {
            self.screen.cut()
        } else if self.wants() && self.shot + APART <= Instant::now() {
            let is_new = std::mem::take(&mut self.is_new);
            let cut = if is_new { self.screen.cut() } else { Ok(()) };
            cut.and_then(|()| self.screen.shoot(Why::Film, !is_new))
        } else {
            Ok(())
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
        if self.is_as_drawn {
            (self.size.width, self.size.height) = (shot.width, shot.height);
        }
        if why == Why::Film {
            self.is_drawing = true;
            self.shot = Instant::now();
        }
        let draws = self.draws.clone();
        tokio::task::spawn_blocking(move || draws.send((why, shot.png())));
    }

    fn drew(&mut self, why: Why, picture: Result<Vec<u8>>) -> Result<()> {
        if why == Why::Look {
            let failed = |why: &Error| CallFailed::Failed {
                why: why.to_string(),
            };
            let picture = picture.map(|png| Opaque {
                format: PNG.into(),
                bytes: png.into(),
            });
            for request in std::mem::take(&mut self.looks) {
                let answer = picture.as_ref().map(Opaque::clone).map_err(failed);
                self.voice.say(Said::Answer(request, answer));
            }
            return Ok(());
        }
        self.is_drawing = false;
        self.outlet.draw(picture?.into());
        self.outlet.show(self.size, &self.voice);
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
