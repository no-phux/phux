//! What the compositor says, and what is kept of it.

use std::fs::File;
use std::io::{Result, Write as _};
use std::os::fd::AsFd as _;

use rustix::fs::{MemfdFlags, memfd_create};
use wayland_client::globals::GlobalListContents;
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_output::{self, WlOutput};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::protocol::wl_shm::{Format, WlShm};
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::{
    Connection, Dispatch, QueueHandle, WEnum, delegate_noop, event_created_child,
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

use super::{Asked, Offer, Shot, State, lacks};

impl Asked {
    pub(super) fn ends(self) -> Option<Shot> {
        self.frame.destroy();
        self.shot.map(|(shot, buffer)| {
            buffer.destroy();
            shot
        })
    }
}

impl State {
    pub(super) fn output(&self, name: Option<&str>) -> Result<WlOutput> {
        let mut all = self.outputs.iter();
        let found = all.find(|one| name.is_none_or(|name| name == one.called));
        let found = found.map(|one| one.of.clone());
        found.ok_or_else(|| {
            let all = self.outputs.iter().map(|one| one.called.as_str());
            let all = all.collect::<Vec<_>>().join(", ");
            lacks(format!("it is not one of these: {all}"))
        })
    }

    /// An error: there will be no more pictures of `output`.
    pub(super) fn is_there(&self, output: &WlOutput) -> Result<()> {
        if self.is_unknown {
            return Err(lacks("its pixels are of an unknown kind"));
        }
        if self.outputs.iter().any(|one| one.of == *output) {
            return Ok(());
        }
        Err(lacks("its monitor was taken away"))
    }

    /// Give sway a place to draw into.
    fn place(&mut self, frame: &ZwlrScreencopyFrameV1) {
        let Some(asked) = self.asked.iter().find(|one| one.frame == *frame) else {
            return;
        };
        let Some((_, buffer)) = &asked.shot else {
            self.is_unknown = true;
            return;
        };
        if asked.waits {
            asked.frame.copy_with_damage(buffer);
        } else {
            asked.frame.copy(buffer);
        }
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
            if let Some(one) = all.find(|one| one.of == *output) {
                one.called = name;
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
            Event::BufferDone => state.place(frame),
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
        state: &mut Self,
        _: &WlRegistry,
        event: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::GlobalRemove { name } = event {
            state.outputs.retain(|one| one.number != name);
        }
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
