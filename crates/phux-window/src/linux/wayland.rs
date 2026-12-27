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
use wayland_client::globals::{GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_output::{self, WlOutput};
use wayland_client::protocol::wl_pointer::{Axis, AxisSource, ButtonState};
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::protocol::wl_shm::{Format, WlShm};
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::{
    Connection, Dispatch, EventQueue, QueueHandle, WEnum, delegate_noop, event_created_child,
};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1;
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1;
use wayland_protocols_wlr::data_control::v1::client::zwlr_data_control_device_v1::{
    self, EVT_DATA_OFFER_OPCODE, ZwlrDataControlDeviceV1,
};
use wayland_protocols_wlr::data_control::v1::client::zwlr_data_control_manager_v1::ZwlrDataControlManagerV1;
use wayland_protocols_wlr::data_control::v1::client::zwlr_data_control_offer_v1::{
    self, ZwlrDataControlOfferV1,
};
use wayland_protocols_wlr::data_control::v1::client::zwlr_data_control_source_v1::{
    self, ZwlrDataControlSourceV1,
};
use wayland_protocols_wlr::screencopy::v1::client::zwlr_screencopy_frame_v1::{
    self, Flags, ZwlrScreencopyFrameV1,
};
use wayland_protocols_wlr::screencopy::v1::client::zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1;
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1;
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1;

use super::keys::Act;
use super::picture::Shot;

/// What a text is called, the best first.
const TEXT: [&str; 4] = [
    "text/plain;charset=utf-8",
    "UTF8_STRING",
    "text/plain",
    "STRING",
];
/// The left button, as the kernel counts them.
const LEFT: u32 = 0x110;
/// How far one notch of a wheel goes, in points.
const NOTCH: f64 = 15.0;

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

/// Something that a program there copied.
#[derive(Debug)]
struct Offer {
    of: ZwlrDataControlOfferV1,
    kinds: Vec<String>,
}

#[derive(Debug)]
struct State {
    shm: WlShm,
    /// Its outputs, and what they are called.
    outputs: Vec<(WlOutput, String)>,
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
                (
                    globals.registry().bind(one.name, version, &to, ()),
                    String::new(),
                )
            })
            .collect(),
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

    fn time(&self) -> u32 {
        // It wraps, as that of every compositor.
        u32::try_from(self.began.elapsed().as_millis() % u128::from(u32::MAX)).unwrap_or(0)
    }

    /// Put the pointer at this pixel, of a screen of that size.
    pub(crate) fn points(&self, (x, y): (u32, u32), (width, height): (u32, u32)) -> Result<()> {
        let (x, y) = (x.min(width - 1), y.min(height - 1));
        self.pointer
            .motion_absolute(self.time(), x, y, width, height);
        self.pointer.frame();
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

impl Asked {
    fn ends(self) -> Option<Shot> {
        self.frame.destroy();
        self.shot.map(|(shot, buffer)| {
            buffer.destroy();
            shot
        })
    }
}

impl State {
    fn output(&self, name: Option<&str>) -> Result<WlOutput> {
        let mut all = self.outputs.iter();
        let found = all.find(|(_, called)| name.is_none_or(|name| name == called));
        let found = found.map(|(output, _)| output.clone());
        found.ok_or_else(|| {
            let all = self.outputs.iter().map(|(_, called)| called.as_str());
            let all = all.collect::<Vec<_>>().join(", ");
            lacks(format!("it is not one of these: {all}"))
        })
    }

    /// Give sway a place to draw into.
    fn place(&self, frame: &ZwlrScreencopyFrameV1) -> Result<()> {
        let Some(asked) = self.asked.iter().find(|one| one.frame == *frame) else {
            return Ok(());
        };
        let Some((_, buffer)) = &asked.shot else {
            return Err(lacks("its pixels are of an unknown kind"));
        };
        if asked.waits {
            asked.frame.copy_with_damage(buffer);
        } else {
            asked.frame.copy(buffer);
        }
        Ok(())
    }

    /// Make room for the pixels of this shape.
    fn room(
        &self,
        format: Format,
        (width, height, stride): (u32, u32, u32),
        to: &QueueHandle<Self>,
    ) -> Option<(Shot, WlBuffer)> {
        let is_red_first = match format {
            Format::Argb8888 | Format::Xrgb8888 => false,
            Format::Abgr8888 | Format::Xbgr8888 => true,
            _ => return None,
        };
        let side = |pixels: u32| i32::try_from(pixels).ok();
        let bytes = side(stride.checked_mul(height)?)?;
        let pixels = File::from(memfd_create("phux-picture", MemfdFlags::CLOEXEC).ok()?);
        pixels.set_len(u64::from(stride) * u64::from(height)).ok()?;
        let pool = self.shm.create_pool(pixels.as_fd(), bytes, to, ());
        let (across, down) = (side(width)?, side(height)?);
        let buffer = pool.create_buffer(0, across, down, side(stride)?, format, to, ());
        pool.destroy();
        let shot = Shot {
            pixels,
            width,
            height,
            stride,
            is_red_first,
            is_flipped: false,
        };
        Some((shot, buffer))
    }

    fn done(&mut self, frame: &ZwlrScreencopyFrameV1, is_there: bool) {
        if let Some(at) = self.asked.iter().position(|one| one.frame == *frame) {
            let asked = self.asked.swap_remove(at);
            let why = asked.why;
            let shot = asked.ends().filter(|_| is_there);
            self.taken.push_back((why, shot));
        }
    }

    /// Let go of what nobody can ask for any more.
    fn forget(&mut self) {
        let (copied, marked) = (self.copied.clone(), self.marked.clone());
        self.offers.retain(|offer| {
            let of = Some(&offer.of);
            let is_there = of == copied.as_ref() || of == marked.as_ref();
            if !is_there {
                offer.of.destroy();
            }
            is_there
        });
    }
}

impl Dispatch<WlOutput, ()> for State {
    fn event(
        state: &mut Self,
        output: &WlOutput,
        event: wl_output::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_output::Event::Name { name } = event {
            let mut all = state.outputs.iter_mut();
            if let Some(one) = all.find(|(one, _)| one == output) {
                one.1 = name;
            }
        }
    }
}

impl Dispatch<ZwlrScreencopyFrameV1, ()> for State {
    fn event(
        state: &mut Self,
        frame: &ZwlrScreencopyFrameV1,
        event: zwlr_screencopy_frame_v1::Event,
        (): &(),
        _: &Connection,
        to: &QueueHandle<Self>,
    ) {
        use zwlr_screencopy_frame_v1::Event;
        match event {
            Event::Buffer {
                format: WEnum::Value(format),
                width,
                height,
                stride,
            } => {
                let room = state.room(format, (width, height, stride), to);
                if let Some(one) = state.asked.iter_mut().find(|one| one.frame == *frame) {
                    one.shot = room;
                }
            }
            Event::BufferDone => {
                if let Err(why) = state.place(frame) {
                    tracing::warn!(%why);
                    state.done(frame, false);
                }
            }
            Event::Flags {
                flags: WEnum::Value(flags),
            } => {
                let one = state.asked.iter_mut().find(|one| one.frame == *frame);
                if let Some((shot, _)) = one.and_then(|one| one.shot.as_mut()) {
                    shot.is_flipped = flags.contains(Flags::YInvert);
                }
            }
            Event::Ready { .. } => state.done(frame, true),
            Event::Failed => state.done(frame, false),
            _ => {}
        }
    }
}

impl Dispatch<ZwlrDataControlDeviceV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &ZwlrDataControlDeviceV1,
        event: zwlr_data_control_device_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwlr_data_control_device_v1::Event;
        match event {
            Event::DataOffer { id } => {
                let kinds = Vec::new();
                state.offers.push(Offer { of: id, kinds });
            }
            Event::Selection { id } => {
                state.is_marked_last &= id.is_none();
                state.copied = id;
                state.forget();
            }
            Event::PrimarySelection { id } => {
                state.is_marked_last |= id.is_some();
                state.marked = id;
                state.forget();
            }
            _ => {}
        }
    }

    event_created_child!(State, ZwlrDataControlDeviceV1, [
        EVT_DATA_OFFER_OPCODE => (ZwlrDataControlOfferV1, ()),
    ]);
}

impl Dispatch<ZwlrDataControlOfferV1, ()> for State {
    fn event(
        state: &mut Self,
        offer: &ZwlrDataControlOfferV1,
        event: zwlr_data_control_offer_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwlr_data_control_offer_v1::Event::Offer { mime_type } = event {
            let mut offers = state.offers.iter_mut();
            if let Some(one) = offers.find(|one| one.of == *offer) {
                one.kinds.push(mime_type);
            }
        }
    }
}

impl Dispatch<ZwlrDataControlSourceV1, String> for State {
    fn event(
        _: &mut Self,
        source: &ZwlrDataControlSourceV1,
        event: zwlr_data_control_source_v1::Event,
        text: &String,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwlr_data_control_source_v1::Event;
        match event {
            Event::Send { fd, .. } => {
                let text = text.clone();
                // Whoever reads it may take its time.
                std::thread::spawn(move || File::from(fd).write_all(text.as_bytes()));
            }
            Event::Cancelled => source.destroy(),
            _ => {}
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as wayland_client::Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(State: ignore WlBuffer);
delegate_noop!(State: ignore WlSeat);
delegate_noop!(State: ignore WlShm);
delegate_noop!(State: WlShmPool);
delegate_noop!(State: ZwlrScreencopyManagerV1);
delegate_noop!(State: ZwlrDataControlManagerV1);
delegate_noop!(State: ZwlrVirtualPointerManagerV1);
delegate_noop!(State: ZwlrVirtualPointerV1);
delegate_noop!(State: ZwpVirtualKeyboardManagerV1);
delegate_noop!(State: ZwpVirtualKeyboardV1);
