//! Pictures of a program or a screen of a Mac, and hands on it.
//!
//! A whole screen is filmed by `phux-screen`: macOS says when something changed. A
//! look is a picture of that film too, so that a place in it is a place in what
//! others see. Of the front window of a program, pictures are taken again and
//! again while somebody looks, and only one that differs is a new one.

mod png;

use std::fs::File;
use std::io::{Error, Result, Write as _};
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError, mpsc as line};
use std::time::{Duration, Instant};

use core_graphics::display::CGDisplay;
use core_graphics::event::{
    CGEvent, CGEventFlags, CGEventTapLocation, CGEventType, CGMouseButton, EventField,
    ScrollEventUnit,
};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use core_graphics::geometry::CGPoint;
use phux_protocol::input::key::ModSet;
use phux_screen::{Film, Picture};
use tokio::sync::mpsc;
use tokio::task::AbortHandle;

use super::keys::Act;
use super::{allowed, desktop};
use crate::declare::JPEG;

/// Two pictures are this far apart at least when nothing changed.
const LOOKS_EVERY: Duration = Duration::from_millis(100);
/// How many pictures of a screen macOS makes in a second at most, and how long
/// one is: enough to read what is on a dense display.
const RATE: u32 = 30;
const LONGEST: usize = 2560;
/// How well a JPEG keeps small text.
const QUALITY: f64 = 0.8;
/// How long it is known where a window is, and that its program is in front.
const KNOWN_FOR: Duration = Duration::from_millis(500);
/// A program needs a moment until it is in front.
const COMES_WITHIN: Duration = Duration::from_millis(150);
/// Two clicks within this time and place are one double click.
const TWICE_WITHIN: Duration = Duration::from_millis(400);

/// What is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Target {
    /// A screen; the main one is the first.
    Screen(usize),
    /// The front window of this program.
    Program(i32),
}

/// What a shot was asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Why {
    /// The film: as soon as something changed.
    Film,
    /// Somebody asked for a picture of now.
    Look,
}

/// A picture.
#[derive(Debug)]
pub(crate) struct Shot {
    image: Image,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

#[derive(Debug)]
enum Image {
    /// One of a film.
    Film(Picture),
    /// As `screencapture` wrote it.
    Png(Vec<u8>),
}

/// The film of a screen, while somebody looks, and the number of the last picture
/// that was taken of it.
#[derive(Debug, Default)]
struct Filming {
    film: Option<Arc<Film>>,
    last: u64,
}

/// A shot, or `None` when there is none now.
pub(crate) type Taken = (Why, Option<Shot>);

/// Where it is on the desktop, in points, and whose it is.
#[derive(Debug, Clone, Copy)]
struct Place {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    window: Option<(u32, i32)>,
    /// Nothing of another program lies over it.
    in_front: bool,
}

impl Place {
    fn has(&self, (x, y): (f64, f64)) -> bool {
        (self.x..self.x + self.width).contains(&x) && (self.y..self.y + self.height).contains(&y)
    }
}

/// What the hands do.
#[derive(Debug)]
enum Does {
    Acts(Vec<Act>),
    /// To this part of the width and of the height.
    Points(f64, f64),
    Button(u32, bool),
    /// By so many points.
    Turns(f64, f64),
    /// The left button, at this point of the desktop.
    Clicks(f64, f64),
}

#[derive(Debug)]
pub(crate) struct Screen {
    target: Target,
    folder: PathBuf,
    /// How many shots were asked for. Each has a file of its own, as one that
    /// nobody waits for any more may still be taken.
    count: u64,
    /// The last picture of a program.
    newest: Arc<Mutex<Vec<u8>>>,
    filming: Arc<Mutex<Filming>>,
    film: Option<AbortHandle>,
    looks: bool,
    takes: mpsc::UnboundedSender<Result<Taken>>,
    shots: mpsc::UnboundedReceiver<Result<Taken>>,
    hands: line::Sender<Does>,
}

impl Shot {
    /// The picture in each of `formats`, all with one pixel of `every` so many in
    /// both directions, or of more: one that phux would not take is made smaller. It
    /// says of how many.
    pub(crate) fn files(&self, formats: &[&str], mut every: u32) -> Result<(u32, Vec<Vec<u8>>)> {
        let picture = match &self.image {
            // It is small enough already, and its size is that of the picture.
            Image::Png(png) => return Ok((1, vec![png.clone()])),
            Image::Film(picture) => picture,
        };
        loop {
            let file = |format: &&str| {
                if *format == JPEG {
                    picture.jpeg(QUALITY, every)
                } else {
                    picture.png(every)
                }
            };
            let files = formats.iter().map(file).collect::<Result<Vec<_>>>()?;
            if files.iter().all(|file| file.len() <= phux_tile::LARGEST) {
                return Ok((every, files));
            }
            every *= 2;
        }
    }
}

/// Where the target is now, or `None` when it shows nothing, as a screen that is
/// asleep. An error: it is gone. This waits.
fn place(target: Target) -> Result<Option<Place>> {
    let pid = match target {
        Target::Screen(number) => return Ok(screen(number)),
        Target::Program(pid) => pid,
    };
    if !desktop::runs(pid) {
        return Err(Error::other("the program ended"));
    }
    let all = windows();
    // The front one of all is the first.
    let in_front = all.first().is_some_and(|one| one.is_seen && one.pid == pid);
    let window = all.iter().find(|one| one.pid == pid && one.is_seen);
    Ok(window.map(|window| Place {
        x: window.x,
        y: window.y,
        width: window.width,
        height: window.height,
        window: Some((window.id, pid)),
        in_front,
    }))
}

/// Which screen that is, or `None` when it is asleep or gone.
fn display(number: usize) -> Option<u32> {
    let all = CGDisplay::active_displays().unwrap_or_default();
    all.get(number).copied()
}

fn screen(number: usize) -> Option<Place> {
    let bounds = CGDisplay::new(display(number)?).bounds();
    Some(Place {
        x: bounds.origin.x,
        y: bounds.origin.y,
        width: bounds.size.width,
        height: bounds.size.height,
        window: None,
        in_front: true,
    })
}

/// What is open now. That macOS did not say it once does not end a tile.
fn windows() -> Vec<desktop::Window> {
    desktop::windows().unwrap_or_else(|why| {
        tracing::warn!(%why, "macOS does not say what windows there are");
        Vec::new()
    })
}

/// A picture of the window at `place`.
fn shoot(place: Option<Place>, file: &Path) -> Result<Option<Shot>> {
    let Some((id, _)) = place.and_then(|place| place.window) else {
        return Ok(None);
    };
    let mut command = Command::new("/usr/sbin/screencapture");
    // No sound, no shadow around a window.
    command
        .args(["-x", "-o", "-t", "png"])
        .arg(format!("-l{id}"));
    let said = command.arg(file).stdin(Stdio::null()).output()?;
    let shot = if said.status.success() {
        fitting(file)
    } else {
        None
    };
    let _ = std::fs::remove_file(file);
    Ok(shot)
}

/// The picture in `file`. One that phux would not take is made half as wide.
fn fitting(file: &Path) -> Option<Shot> {
    loop {
        let png = std::fs::read(file).ok()?;
        let (width, height) = png::size_of(&png)?;
        if png.len() <= phux_tile::LARGEST {
            let image = Image::Png(png);
            return Some(Shot {
                image,
                width,
                height,
            });
        }
        let mut smaller = Command::new("/usr/bin/sips");
        smaller.args(["--resampleWidth", &(width / 2).to_string()]);
        let said = smaller.arg(file).stdin(Stdio::null()).output().ok()?;
        said.status.success().then_some(())?;
    }
}

impl Filming {
    /// The film of that screen as it is now, begun if there is none, or `None` when
    /// it shows nothing.
    fn film(&mut self, number: usize) -> Option<Arc<Film>> {
        self.film.take_if(|film| !film.fits());
        if self.film.is_none() {
            let film = display(number).map(|id| Film::of(id, RATE, LONGEST))?;
            // It may have gone to sleep, or the person said no. It is tried again.
            let film = film.inspect_err(|why| tracing::warn!(%why, "a screen is not filmed"));
            self.film = Some(Arc::new(film.ok()?));
            self.last = 0;
        }
        self.film.clone()
    }
}

/// The next picture of a screen: of now, or once something `changed`.
fn films(
    number: usize,
    why: Why,
    changed: bool,
    filming: &Mutex<Filming>,
    goes_on: impl Fn() -> bool,
) -> Taken {
    let locks = || filming.lock().unwrap_or_else(PoisonError::into_inner);
    while goes_on() {
        let mut now = locks();
        let Some(film) = now.film(number) else {
            return (why, None);
        };
        let after = if changed { now.last } else { 0 };
        drop(now);
        match film.next(after, LOOKS_EVERY) {
            Ok(Some((count, picture))) => {
                if why == Why::Film {
                    locks().last = count;
                }
                let (width, height) = picture.sides();
                let image = Image::Film(picture);
                let shot = Shot {
                    image,
                    width,
                    height,
                };
                return (why, Some(shot));
            }
            Ok(None) => {}
            Err(ended) => {
                tracing::debug!(%ended, "the film of a screen ended");
                locks().film = None;
                return (why, None);
            }
        }
    }
    // Nobody looks any more, and it may have begun only now.
    locks().film = None;
    (why, None)
}

/// Take one of a program, and go on until it is another than the newest if it is
/// to be one.
fn takes(
    target: Target,
    why: Why,
    changed: bool,
    file: &Path,
    newest: &Mutex<Vec<u8>>,
    goes_on: impl Fn() -> bool,
) -> Result<Taken> {
    let mut there = None;
    let mut known: Option<Instant> = None;
    while goes_on() {
        if known.is_none_or(|at| at.elapsed() > KNOWN_FOR) {
            there = place(target)?;
            known = Some(Instant::now());
        }
        let shot = shoot(there, file)?;
        if why == Why::Look {
            return Ok((why, shot));
        }
        let mut newest = newest.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(Image::Png(png)) = shot.as_ref().map(|shot| &shot.image)
            && (!changed || *newest != *png)
        {
            newest.clone_from(png);
            return Ok((why, shot));
        }
        drop(newest);
        std::thread::sleep(LOOKS_EVERY);
    }
    Ok((why, None))
}

impl Screen {
    /// See `target`, and have hands on it. Its pictures go through `folder`.
    pub(crate) fn of(target: Target, folder: PathBuf) -> Result<Self> {
        if place(target)?.is_none() && matches!(target, Target::Screen(_)) {
            return Err(Error::other("there is no such screen, or it is asleep"));
        }
        if matches!(target, Target::Program(_)) {
            std::fs::create_dir_all(&folder)?;
        }
        let (takes, shots) = mpsc::unbounded_channel();
        let (hands, does) = line::channel();
        std::thread::spawn(move || {
            let mut hands = Hands::of(target);
            while let Ok(what) = does.recv() {
                if let Err(why) = hands.does(what) {
                    tracing::warn!(%why, "something was not done in a window");
                }
            }
        });
        Ok(Self {
            target,
            folder,
            count: 0,
            newest: Arc::default(),
            filming: Arc::default(),
            film: None,
            looks: false,
            takes,
            shots,
            hands,
        })
    }

    /// Wait for the next shot. An error: what it shows is gone.
    pub(crate) async fn next(&mut self) -> Result<Taken> {
        let taken = self.shots.recv().await;
        let taken = taken.unwrap_or_else(|| Err(Error::other("nobody takes pictures")))?;
        match taken.0 {
            Why::Film => self.film = None,
            Why::Look => self.looks = false,
        }
        Ok(taken)
    }

    /// Ask for a shot, of now or once something `changed`. [`Self::next`] has it.
    #[expect(
        clippy::unnecessary_wraps,
        reason = "on Linux the compositor may be gone"
    )]
    pub(crate) fn shoot(&mut self, why: Why, changed: bool) -> Result<()> {
        let is_asked = match why {
            Why::Film => self.film.is_some(),
            Why::Look => std::mem::replace(&mut self.looks, true),
        };
        if is_asked {
            return Ok(());
        }
        self.count += 1;
        let file = self.folder.join(format!("{}.png", self.count));
        let target = self.target;
        let (newest, to) = (Arc::clone(&self.newest), self.takes.clone());
        let filming = Arc::clone(&self.filming);
        let (is_wanted, ends) = line::channel::<()>();
        let task = tokio::spawn(async move {
            // Dropped when the film is cut, which the thread then hears.
            let _is_wanted = is_wanted;
            let goes_on = move || matches!(ends.try_recv(), Err(line::TryRecvError::Empty));
            let taken = tokio::task::spawn_blocking(move || match target {
                Target::Screen(number) => Ok(films(number, why, changed, &filming, goes_on)),
                Target::Program(_) => takes(target, why, changed, &file, &newest, goes_on),
            });
            let taken = taken.await.unwrap_or_else(|why| Err(Error::other(why)));
            let _ = to.send(taken);
        });
        if why == Why::Film {
            self.film = Some(task.abort_handle());
        }
        Ok(())
    }

    /// Wait no longer for one of the film.
    #[expect(
        clippy::unnecessary_wraps,
        reason = "on Linux the compositor may be gone"
    )]
    pub(crate) fn cut(&mut self) -> Result<()> {
        if let Some(film) = self.film.take() {
            film.abort();
        }
        Ok(())
    }

    /// Nobody looks at the film. macOS then stops telling the person that their
    /// screen is seen.
    pub(crate) fn rests(&mut self) -> Result<()> {
        self.cut()?;
        // Who has the lock may be waiting for macOS, and lets go of it by itself.
        if !self.looks
            && let Ok(mut now) = self.filming.try_lock()
        {
            now.film = None;
        }
        Ok(())
    }

    fn does(&self, what: Does) -> Result<()> {
        self.hands.send(what).map_err(Error::other)
    }

    /// Put the pointer at this pixel, of a picture of that size.
    pub(crate) fn points(&self, (x, y): (u32, u32), (width, height): (u32, u32)) -> Result<()> {
        let part = |at: u32, of: u32| f64::from(at.min(of.max(1) - 1)) / f64::from(of.max(1));
        self.does(Does::Points(part(x, width), part(y, height)))
    }

    /// Click at this point of the desktop.
    pub(crate) fn clicks_at(&self, x: f64, y: f64) -> Result<()> {
        self.does(Does::Clicks(x, y))
    }

    /// The left button is 0, the right one 1, the middle one 2.
    pub(crate) fn button(&self, number: u32, is_down: bool) -> Result<()> {
        self.does(Does::Button(number, is_down))
    }

    /// Scroll by so many points, down and to the right.
    pub(crate) fn wheel(&self, dx: f64, dy: f64) -> Result<()> {
        self.does(Does::Turns(dx, dy))
    }

    /// Turn the wheel by one notch, down or to the right.
    pub(crate) fn notch(&self, is_level: bool, by: i32) -> Result<()> {
        let far = 40.0 * f64::from(by);
        let (dx, dy) = if is_level { (far, 0.0) } else { (0.0, far) };
        self.wheel(dx, dy)
    }

    /// Do these on the keyboard.
    pub(crate) fn acts(&self, acts: &[Act]) -> Result<()> {
        self.does(Does::Acts(acts.to_vec()))
    }

    /// Have `text` in the clipboard of this Mac.
    #[expect(
        clippy::unused_self,
        clippy::needless_pass_by_value,
        reason = "on Linux each screen has its own, which keeps it"
    )]
    pub(crate) fn copies(&self, text: String) -> Result<()> {
        let mut copies = Command::new("/usr/bin/pbcopy")
            .env("LC_CTYPE", "UTF-8")
            .stdin(Stdio::piped())
            .spawn()?;
        if let Some(mut to) = copies.stdin.take() {
            to.write_all(text.as_bytes())?;
        }
        copies.wait().map(drop)
    }

    /// Where the text comes out that was copied last. A Mac does not say what is
    /// only marked.
    #[expect(clippy::unused_self, reason = "on Linux each screen has its own")]
    pub(crate) fn copied(&self) -> Result<Option<File>> {
        let mut pastes = Command::new("/usr/bin/pbpaste")
            .env("LC_CTYPE", "UTF-8")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()?;
        let from = pastes.stdout.take();
        std::thread::spawn(move || pastes.wait());
        Ok(from.map(|from| File::from(OwnedFd::from(from))))
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        self.cut().ok();
    }
}

/// The hands, on a thread of their own: a Mac takes its time.
struct Hands {
    target: Target,
    place: Option<(Place, Instant)>,
    at: (f64, f64),
    held: ModSet,
    /// Which button is down.
    button: Option<u32>,
    /// When and where it was pressed last, and how often in a row.
    clicked: Option<(Instant, (f64, f64), i64)>,
}

fn flags(mods: ModSet) -> CGEventFlags {
    let bits = [
        (ModSet::SHIFT, CGEventFlags::CGEventFlagShift),
        (ModSet::CTRL, CGEventFlags::CGEventFlagControl),
        (ModSet::ALT, CGEventFlags::CGEventFlagAlternate),
        (ModSet::SUPER, CGEventFlags::CGEventFlagCommand),
    ];
    let held = bits.into_iter().filter(|(of, _)| mods.contains(*of));
    held.map(|(_, flag)| flag).collect()
}

fn source() -> Result<CGEventSource> {
    let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState);
    source.map_err(|()| Error::other("macOS takes no input"))
}

fn made(event: std::result::Result<CGEvent, ()>) -> Result<CGEvent> {
    event.map_err(|()| Error::other("macOS does not take that"))
}

impl Hands {
    const fn of(target: Target) -> Self {
        Self {
            target,
            place: None,
            at: (0.0, 0.0),
            held: ModSet::empty(),
            button: None,
            clicked: None,
        }
    }

    /// Where it is now, with its program in front: what the pointer does lands
    /// on whatever lies on top. While a button is held it stays where it was.
    fn place(&mut self) -> Result<Place> {
        if let Some((place, at)) = self.place
            && (self.button.is_some() || at.elapsed() < KNOWN_FOR)
        {
            return Ok(place);
        }
        self.place = None;
        let shown = || place(self.target)?.ok_or_else(|| Error::other("it shows nothing now"));
        let mut there = shown()?;
        if let Some((_, pid)) = there.window.filter(|_| !there.in_front) {
            desktop::to_front(pid)?;
            std::thread::sleep(COMES_WITHIN);
            there = shown()?;
        }
        if !there.in_front {
            return Err(Error::other("another program stays in front of it"));
        }
        self.place = Some((there, Instant::now()));
        Ok(there)
    }

    fn does(&mut self, what: Does) -> Result<()> {
        allowed::acts().map_err(Error::other)?;
        let place = self.place()?;
        match what {
            Does::Acts(acts) => {
                for act in acts {
                    self.acts(act, place)?;
                }
                Ok(())
            }
            Does::Points(x, y) => {
                self.at = (
                    x.mul_add(place.width, place.x),
                    y.mul_add(place.height, place.y),
                );
                let kind = match self.button {
                    None => CGEventType::MouseMoved,
                    Some(0) => CGEventType::LeftMouseDragged,
                    Some(1) => CGEventType::RightMouseDragged,
                    Some(_) => CGEventType::OtherMouseDragged,
                };
                self.mouse(kind, self.button.unwrap_or(0))
            }
            Does::Button(number, is_down) => self.presses(number, is_down),
            Does::Clicks(x, y) => {
                if !place.has((x, y)) {
                    return Err(Error::other("that is not in the window that is shown"));
                }
                self.at = (x, y);
                self.mouse(CGEventType::MouseMoved, 0)?;
                self.presses(0, true)?;
                self.presses(0, false)
            }
            Does::Turns(dx, dy) => {
                #[expect(clippy::cast_possible_truncation, reason = "nobody scrolls that far")]
                let by = |far: f64| -far.round() as i32;
                let pixels = ScrollEventUnit::PIXEL;
                let event = CGEvent::new_scroll_event(source()?, pixels, 2, by(dy), by(dx), 0);
                made(event)?.post(CGEventTapLocation::HID);
                Ok(())
            }
        }
    }

    fn acts(&mut self, act: Act, place: Place) -> Result<()> {
        let (code, is_down, held, text) = match act {
            Act::Holds(held) => {
                self.held = held;
                return Ok(());
            }
            Act::Key {
                code,
                is_down,
                held,
                text,
            } => (code, is_down, held, text),
        };
        let event = made(CGEvent::new_keyboard_event(source()?, code, is_down))?;
        event.set_flags(flags(held));
        if let Some(text) = text {
            event.set_string(&text);
        }
        // Straight to its program, so that nothing is typed into another one
        // that came to the front meanwhile.
        match place.window {
            Some((_, pid)) => event.post_to_pid(pid),
            None => event.post(CGEventTapLocation::HID),
        }
        Ok(())
    }

    fn presses(&mut self, number: u32, is_down: bool) -> Result<()> {
        if !is_down && self.button != Some(number) {
            // It never went down, as something else was in front then.
            return Ok(());
        }
        if is_down {
            let again = self
                .clicked
                .filter(|(when, at, _)| when.elapsed() < TWICE_WITHIN && *at == self.at);
            let times = again.map_or(1, |(_, _, times)| times + 1);
            self.clicked = Some((Instant::now(), self.at, times));
        }
        self.button = is_down.then_some(number);
        let kind = match (number, is_down) {
            (0, true) => CGEventType::LeftMouseDown,
            (0, false) => CGEventType::LeftMouseUp,
            (1, true) => CGEventType::RightMouseDown,
            (1, false) => CGEventType::RightMouseUp,
            (_, true) => CGEventType::OtherMouseDown,
            (_, false) => CGEventType::OtherMouseUp,
        };
        self.mouse(kind, number)
    }

    fn mouse(&self, kind: CGEventType, number: u32) -> Result<()> {
        let button = match number {
            0 => CGMouseButton::Left,
            1 => CGMouseButton::Right,
            _ => CGMouseButton::Center,
        };
        let at = CGPoint::new(self.at.0, self.at.1);
        let event = made(CGEvent::new_mouse_event(source()?, kind, at, button))?;
        event.set_flags(flags(self.held));
        if number > 2 {
            event.set_integer_value_field(EventField::MOUSE_EVENT_BUTTON_NUMBER, number.into());
        }
        if !matches!(kind, CGEventType::MouseMoved) {
            let times = self.clicked.map_or(1, |(_, _, times)| times);
            event.set_integer_value_field(EventField::MOUSE_EVENT_CLICK_STATE, times);
        }
        event.post(CGEventTapLocation::HID);
        Ok(())
    }
}
