//! A client of a screen: what it shows, and hands of our own on it.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{Error, ErrorKind, Result, Write as _};
use std::os::fd::AsFd as _;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Instant;

use rustix::fs::{MemfdFlags, memfd_create};
use tokio::io::Interest;
use wayland_client::backend::WaylandError;
use wayland_client::globals::{GlobalList, registry_queue_init};
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_output::WlOutput;
use wayland_client::protocol::wl_pointer::{Axis, AxisSource, ButtonState};
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::protocol::wl_shm::WlShm;
use wayland_client::{Connection, EventQueue};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1;
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1;
use wayland_protocols_wlr::data_control::v1::client::zwlr_data_control_device_v1::ZwlrDataControlDeviceV1;
use wayland_protocols_wlr::data_control::v1::client::zwlr_data_control_manager_v1::ZwlrDataControlManagerV1;
use wayland_protocols_wlr::data_control::v1::client::zwlr_data_control_offer_v1::ZwlrDataControlOfferV1;
use wayland_protocols_wlr::screencopy::v1::client::zwlr_screencopy_frame_v1::ZwlrScreencopyFrameV1;
use wayland_protocols_wlr::screencopy::v1::client::zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1;
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1;
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1;

mod heard;

use super::keys::Act;
use super::picture::Shot;

/// What a text is called, the best first.
const TEXT: [&str; 4] = [
    "text/plain;charset=utf-8",
    "UTF8_STRING",
    "text/plain",
    "STRING",
];
/// Of a pixel, for the pointer.
const PARTS: u32 = 32;
/// The left button, as the kernel counts them.
const LEFT: u32 = 0x110;
/// How far one notch of a wheel goes, in points.
const NOTCH: f64 = 15.0;

/// Why there is no picture, for whoever waits for one.
pub(crate) const fn nothing() -> &'static str {
    "That screen shows nothing now. It may be asleep."
}

/// What a shot was asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Why {
    /// The film: as soon as something changed.
    Film,
    /// Somebody asked for a picture of now.
    Look,
}

/// A shot, or `None` when there is none. That is so when the size changed
/// meanwhile, so whoever still wants one asks again.
pub(crate) type Taken = (Why, Option<Shot>);

/// One shot that was asked for.
#[derive(Debug)]
struct Asked {
    why: Why,
    /// Wait until something changed since the last of the film.
    waits: bool,
    frame: ZwlrScreencopyFrameV1,
    shot: Option<(Shot, WlBuffer)>,
}

/// A monitor.
#[derive(Debug)]
struct Output {
    of: WlOutput,
    /// Its number, by which the compositor says that it is gone.
    number: u32,
    called: String,
}

/// Something that a program there copied.
#[derive(Debug)]
struct Offer {
    of: ZwlrDataControlOfferV1,
    kinds: Vec<String>,
}

#[derive(Debug)]
struct State {
    shm: WlShm,
    outputs: Vec<Output>,
    /// Its pixels are of a kind that is not known here.
    is_unknown: bool,
    asked: Vec<Asked>,
    taken: VecDeque<Taken>,
    offers: Vec<Offer>,
    /// What Ctrl+C took, and what is only marked.
    copied: Option<ZwlrDataControlOfferV1>,
    marked: Option<ZwlrDataControlOfferV1>,
    /// Whether something was marked after that was copied.
    is_marked_last: bool,
}

/// The screen of `socket`.
#[derive(Debug)]
pub(crate) struct Screen {
    link: Connection,
    queue: EventQueue<State>,
    state: State,
    ready: tokio::net::UnixStream,
    began: Instant,
    output: WlOutput,
    shots: ZwlrScreencopyManagerV1,
    pointer: ZwlrVirtualPointerV1,
    keyboard: ZwpVirtualKeyboardV1,
    clipboard: (ZwlrDataControlManagerV1, ZwlrDataControlDeviceV1),
}

fn lacks(why: impl std::fmt::Display) -> Error {
    Error::other(format!("this screen cannot be shown: {why}"))
}

/// Say hello, and learn what outputs there are. This waits for the answer.
fn meets(link: UnixStream) -> Result<(Connection, GlobalList, EventQueue<State>, State)> {
    let link = Connection::from_socket(link).map_err(lacks)?;
    let (globals, mut queue) = registry_queue_init::<State>(&link).map_err(lacks)?;
    let to = queue.handle();
    let all = globals.contents().clone_list();
    let outputs = all.iter().filter(|one| one.interface == "wl_output");
    let mut state = State {
        shm: globals.bind(&to, 1..=1, ()).map_err(lacks)?,
        outputs: outputs
            .map(|one| {
                let version = one.version.min(4);
                Output {
                    of: globals.registry().bind(one.name, version, &to, ()),
                    number: one.name,
                    called: String::new(),
                }
            })
            .collect(),
        is_unknown: false,
        asked: Vec::new(),
        taken: VecDeque::new(),
        offers: Vec::new(),
        copied: None,
        marked: None,
        is_marked_last: false,
    };
    queue.roundtrip(&mut state).map_err(lacks)?;
    Ok((link, globals, queue, state))
}

impl Screen {
    /// Join the screen at `socket`, with a pointer and a keyboard. They stay on
    /// it: a program drops keys while a keyboard comes and goes. It is seen as
    /// the output of this name shows it, or else as the first does.
    pub(crate) async fn join(socket: &Path, name: Option<&str>, keymap: &str) -> Result<Self> {
        let link = UnixStream::connect(socket)?;
        let ready = link.try_clone()?;
        ready.set_nonblocking(true)?;
        let joined = tokio::task::spawn_blocking(move || meets(link));
        let (link, globals, queue, state) = joined.await??;
        let to = queue.handle();
        let output = state.output(name)?;
        let seat: WlSeat = globals.bind(&to, 1..=1, ()).map_err(lacks)?;
        let pointers: ZwlrVirtualPointerManagerV1 = globals.bind(&to, 2..=2, ()).map_err(lacks)?;
        let keyboards: ZwpVirtualKeyboardManagerV1 = globals.bind(&to, 1..=1, ()).map_err(lacks)?;
        let copies: ZwlrDataControlManagerV1 = globals.bind(&to, 2..=2, ()).map_err(lacks)?;
        let clipboard = copies.get_data_device(&seat, &to, ());
        let on = Some(&output);
        let screen = Self {
            state,
            ready: tokio::net::UnixStream::from_std(ready)?,
            began: Instant::now(),
            shots: globals.bind(&to, 3..=3, ()).map_err(lacks)?,
            pointer: pointers.create_virtual_pointer_with_output(Some(&seat), on, &to, ()),
            keyboard: keyboards.create_virtual_keyboard(&seat, &to, ()),
            clipboard: (copies, clipboard),
            output,
            link,
            queue,
        };
        screen.is_keyboard(keymap)?;
        screen.flush()?;
        Ok(screen)
    }

    fn flush(&self) -> Result<()> {
        match self.link.flush() {
            // The next one takes the rest with it.
            Err(WaylandError::Io(why)) if why.kind() == ErrorKind::WouldBlock => Ok(()),
            done => done.map_err(Error::other),
        }
    }

    /// Wait for the next shot. An error: the screen is gone. Being left half
    /// way loses nothing.
    pub(crate) async fn next(&mut self) -> Result<Taken> {
        loop {
            self.queue
                .dispatch_pending(&mut self.state)
                .map_err(Error::other)?;
            if let Some(taken) = self.state.taken.pop_front() {
                return Ok(taken);
            }
            self.state.is_there(&self.output)?;
            self.flush()?;
            let Some(reader) = self.queue.prepare_read() else {
                continue;
            };
            self.ready.readable().await?;
            let reads = || match reader.read() {
                Err(WaylandError::Io(why)) => Err(why),
                read => read.map_err(Error::other),
            };
            match self.ready.try_io(Interest::READABLE, reads) {
                Err(why) if why.kind() != ErrorKind::WouldBlock => return Err(why),
                _ => {}
            }
        }
    }

    /// Ask for a shot, of now or once something `changed`. [`Self::next`] has it.
    pub(crate) fn shoot(&mut self, why: Why, changed: bool) -> Result<()> {
        if self.state.asked.iter().any(|asked| asked.why == why) {
            return Ok(());
        }
        let to = self.queue.handle();
        let frame = self.shots.capture_output(0, &self.output, &to, ());
        self.state.asked.push(Asked {
            why,
            waits: changed,
            frame,
            shot: None,
        });
        self.flush()
    }

    /// Wait no longer for one of the film.
    pub(crate) fn cut(&mut self) -> Result<()> {
        let film = self.state.asked.iter().position(|one| one.why == Why::Film);
        if let Some(film) = film {
            self.state.asked.swap_remove(film).ends();
        }
        self.state.taken.retain(|(why, _)| *why != Why::Film);
        self.flush()
    }

    /// Nobody looks at the film.
    pub(crate) fn rests(&mut self) -> Result<()> {
        self.cut()
    }

    fn time(&self) -> u32 {
        // It wraps, as that of every compositor.
        u32::try_from(self.began.elapsed().as_millis() % u128::from(u32::MAX)).unwrap_or(0)
    }

    /// Put the pointer at this pixel, of a screen of that size.
    pub(crate) fn points(&self, (x, y): (u32, u32), (width, height): (u32, u32)) -> Result<()> {
        let (x, y) = (x.min(width - 1), y.min(height - 1));
        // Xwayland is told of the place and of the step to it, and adds them up
        // until the next one: an X11 program would see a click too far off by
        // the way that the pointer came. So the last step is next to none.
        for part in [1, 0] {
            let (x, y) = (x * PARTS + part, y * PARTS);
            let (width, height) = (width * PARTS, height * PARTS);
            self.pointer
                .motion_absolute(self.time(), x, y, width, height);
            self.pointer.frame();
        }
        self.flush()
    }

    /// The left button is 0, the right one 1, the middle one 2.
    pub(crate) fn button(&self, number: u32, is_down: bool) -> Result<()> {
        let state = if is_down {
            ButtonState::Pressed
        } else {
            ButtonState::Released
        };
        self.pointer.button(self.time(), LEFT + number, state);
        self.pointer.frame();
        self.flush()
    }

    /// Scroll by so many points, down and to the right.
    pub(crate) fn wheel(&self, dx: f64, dy: f64) -> Result<()> {
        for (axis, by) in [(Axis::VerticalScroll, dy), (Axis::HorizontalScroll, dx)] {
            if by != 0.0 {
                // As two fingers do it: a wheel turns by notches.
                self.pointer.axis(self.time(), axis, by);
                self.turned_by(AxisSource::Finger);
                self.pointer.axis_stop(self.time(), axis);
                self.turned_by(AxisSource::Finger);
            }
        }
        self.flush()
    }

    /// End one step of one axis. To sway, a source is that of the axis before
    /// it, and it dies of a step with two sources.
    fn turned_by(&self, source: AxisSource) {
        self.pointer.axis_source(source);
        self.pointer.frame();
    }

    /// Turn the wheel by one notch, down or to the right.
    pub(crate) fn notch(&self, is_level: bool, by: i32) -> Result<()> {
        let axis = if is_level {
            Axis::HorizontalScroll
        } else {
            Axis::VerticalScroll
        };
        let far = NOTCH * f64::from(by);
        self.pointer.axis_discrete(self.time(), axis, far, by);
        self.turned_by(AxisSource::Wheel);
        self.flush()
    }

    fn is_keyboard(&self, keymap: &str) -> Result<()> {
        let mut file = File::from(memfd_create("phux-keymap", MemfdFlags::CLOEXEC)?);
        // It ends with a zero, as a string in C.
        file.write_all(keymap.as_bytes())?;
        file.write_all(&[0])?;
        let size = u32::try_from(keymap.len() + 1).map_err(Error::other)?;
        // The only format that there is: xkb's text.
        self.keyboard.keymap(1, file.as_fd(), size);
        // What it refers to has to be there until this is sent.
        self.flush()
    }

    /// Do these on the keyboard.
    pub(crate) fn acts(&self, acts: &[Act]) -> Result<()> {
        for act in acts {
            match act {
                Act::Keymap(keymap) => self.is_keyboard(keymap)?,
                Act::Mods(held) => self.keyboard.modifiers(*held, 0, 0, 0),
                Act::Key(code, down) => {
                    self.keyboard.key(self.time(), *code, u32::from(*down));
                }
            }
        }
        self.flush()
    }

    /// Have `text` in the clipboard there.
    pub(crate) fn copies(&self, text: String) -> Result<()> {
        let (manager, device) = &self.clipboard;
        let source = manager.create_data_source(&self.queue.handle(), text);
        for kind in TEXT {
            source.offer(kind.to_owned());
        }
        device.set_selection(Some(&source));
        self.flush()
    }

    /// Where the text comes out that was marked or copied there last.
    pub(crate) fn copied(&self) -> Result<Option<File>> {
        let (copied, marked) = (&self.state.copied, &self.state.marked);
        let newest = if self.state.is_marked_last {
            [marked, copied]
        } else {
            [copied, marked]
        };
        for of in newest {
            let there = of.as_ref().and_then(|of| {
                let offer = self.state.offers.iter().find(|offer| offer.of == *of)?;
                let mut kinds = TEXT.into_iter();
                let kind = kinds.find(|kind| offer.kinds.iter().any(|one| one == kind))?;
                Some((&offer.of, kind))
            });
            if let Some((offer, kind)) = there {
                let (from, to) = rustix::pipe::pipe_with(rustix::pipe::PipeFlags::CLOEXEC)?;
                offer.receive(kind.to_owned(), to.as_fd());
                self.flush()?;
                return Ok(Some(File::from(from)));
            }
        }
        Ok(None)
    }
}
