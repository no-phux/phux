//! The chrome's shared controls: one way to build each of a sheet, a
//! heading, a button, a close button, a field, an empty place, a foot and
//! a rule, and the presses, keycaps and tooltips around them. Each takes the window's
//! [`Tokens`] and is built only from tokens and the kit.

use rune::{El, el};
use rune_kit::{IconButton, IconButtonVariant, Keybind};

use super::tokens::{Paint, Tokens};
use crate::desk::Desk;

mod button;
#[cfg(feature = "opencode-view")]
mod card;
mod chip;
mod chrome;
mod close;
mod field;
mod header;
mod sheet;
mod surface;
mod words;

pub(crate) use button::{Button, Size, button, grown};
#[cfg(feature = "opencode-view")]
pub(crate) use card::card;
pub(crate) use chip::{Room, pane_chip, pane_tag};
pub(crate) use chrome::{Rule, footer_hints};
pub(crate) use close::{CloseAt, close_button};
pub(crate) use field::{Field, centred_line};
pub(crate) use header::{Header, HeaderSize};
pub(crate) use sheet::Sheet;
pub(crate) use surface::{Edging, Ground, Surface};
pub(crate) use words::{
    Level, Note, empty_state, error_line, form_type, heading, note, status_line,
};

fn modal(e: El, close: Option<impl Fn(&mut Desk) + 'static>) -> El {
    match close {
        Some(close) => e.modal(true, close),
        None => e.modal(false, |_: &mut Desk| {}),
    }
}

/// [`scrim`] holding `content`. On a phone the modal is the frame the
/// scrim fills (keyed `key`), so it owns the dock under it; the scrim and
/// `content` fill the room above the dock.
pub(crate) fn held(
    key: &str,
    base: El,
    content: impl IntoIterator<Item = El>,
    label: &str,
    close: Option<impl Fn(&mut Desk) + 'static>,
    t: &Tokens,
) -> El {
    let room = base
        .cover()
        .fill(t.roles.layer.scrim.paint())
        .transition(super::motion::family::dialog_scrim(t))
        .children(content);
    modal(super::phone::scrim_frame(key, room, label, t), close)
}

/// A quiet square button around an icon (kit `IconButton`, ghost); `name`
/// is what a screen reader says for it.
pub(crate) fn icon_press(
    glyph: &'static rune::Icon,
    name: &'static str,
    key: impl rune::IntoMemoKey,
    p: &Tokens,
    press: impl Fn(&mut Desk) + 'static,
) -> El {
    icon_press_tx(glyph, name, key, p, move |d, _| press(d))
}

fn icon_press_tx(
    glyph: &'static rune::Icon,
    name: &'static str,
    key: impl rune::IntoMemoKey,
    p: &Tokens,
    press: impl Fn(&mut Desk, &mut rune::Tx) + 'static,
) -> El {
    IconButton::new(glyph)
        .variant(IconButtonVariant::Ghost)
        .label(name)
        .on_press(press)
        .build(&p.kit)
        .key(key)
}

/// Covering the whole of its parent, over what came before it.
pub(crate) trait Cover {
    fn cover(self) -> Self;
}

impl Cover for El {
    fn cover(self) -> Self {
        self.absolute(0.0, 0.0).w_full().h_full()
    }
}

/// Something to press: the hover wash under the pointer, the press wash in
/// its place while held, and the pointer. Every pressed surface is made
/// pressable here, so they all wash and point alike.
pub(crate) trait Pressable {
    fn pressable(self, t: &Tokens) -> El;
}

impl Pressable for El {
    fn pressable(self, t: &Tokens) -> El {
        t.kit.interactive(self).cursor(rune::Cursor::Pointer)
    }
}

/// A new pressable element keyed `key`. Key errors name the caller, not
/// this.
#[track_caller]
pub(crate) fn pressable(key: impl rune::IntoMemoKey, p: &Tokens) -> El {
    el().key(key).pressable(p)
}

/// The selected row or tab: the one treatment.
pub(crate) use super::rows::lifted;

/// A key as the chrome draws one, wherever it names a chord (kit `Keybind`).
pub(crate) fn keycap(key: impl Into<String>, p: &Tokens) -> El {
    keycaps(&[key.into()], p)
}

/// A chord's keys as caps, one per key (`Command::keycaps`): drawing
/// only, since what it does names the chord.
pub(crate) fn keycaps(keys: &[String], p: &Tokens) -> El {
    Keybind::new(keys).build(&p.kit).a11y_hidden()
}

/// `on_drag` for a surface floating over panes. Taking the press stops it,
/// and the wheel with it, reaching the pane underneath, without calling the
/// surface a button as `on_press` would.
pub(crate) const fn keep_from_pane(_: &mut Desk, _: &mut rune::Drag, _: &mut rune::Tx) {}
