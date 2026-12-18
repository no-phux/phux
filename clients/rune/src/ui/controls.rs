//! The chrome's shared controls: one way to build each of a sheet, a
//! heading, a button, a close button, a field, an empty place, a foot and
//! a rule, and the presses, keycaps and tooltips around them. Each takes the window's
//! [`Tokens`] and is built only from tokens and the kit.

use rune::{El, el};
use rune_kit::{IconButton, IconButtonVariant, Keybind};

use super::tokens::{Paint, Tokens};
use crate::desk::Desk;

mod button;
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
pub(crate) use card::{CardSize, card, pressable as pressable_card};
pub(crate) use chip::{Room, pane_chip, pane_tag};
pub(crate) use chrome::{Rule, footer_hints};
pub(crate) use close::{CloseAt, close_button, row_action};
pub(crate) use field::{Field, centred_line};
pub(crate) use header::{Header, HeaderSize};
pub(crate) use sheet::Sheet;
pub(crate) use surface::{Edging, Ground, Surface};
pub(crate) use words::{
    Level, Note, empty_state, error_line, form_type, heading, marked_state, note, status_line,
};

/// The one scrim every modal sits on (`layer.scrim`): `base` over the
/// whole window, fading in and out, trapping focus as a modal named
/// `label`. `close` is what Escape and a press on the scrim do; `None`
/// leaves Escape to the content (the popup's command owns it).
pub(crate) fn scrim(
    base: El,
    label: &str,
    close: Option<impl Fn(&mut Desk) + 'static>,
    t: &Tokens,
) -> El {
    let base = base
        .cover()
        .fill(t.roles.layer.scrim.paint())
        .transition(super::motion::family::dialog_scrim(t))
        .label(label.to_owned());
    modal(base, close)
}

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
    desk: &Desk,
    key: &str,
    base: El,
    content: impl IntoIterator<Item = El>,
    label: &str,
    close: Option<impl Fn(&mut Desk) + 'static>,
    t: &Tokens,
) -> El {
    if desk.phone.is_none() {
        // A desktop sheet's scrim is frosted (`Tokens::frosted_scrim`).
        return scrim(t.frosted_scrim(base), label, close, t).children(content);
    }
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

/// A toolbar button that hands typing back to the terminal after a click.
pub(super) fn terminal_icon_press(
    glyph: &'static rune::Icon,
    name: &'static str,
    key: &'static str,
    p: &Tokens,
    press: impl Fn(&mut Desk) + 'static,
) -> El {
    icon_press_tx(glyph, name, key, p, move |d, tx| {
        press(d);
        return_to_terminal_on_click(tx);
    })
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

/// The terminal takes keys when no Rune control is focused. A mouse click
/// hands them back; keyboard activation leaves focus available for navigation.
pub(super) fn return_to_terminal_on_click(tx: &mut rune::Tx) {
    if !tx.by_keys() {
        tx.blur();
    }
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

/// Shown only while the pointer is on the nearest hover group, and only
/// then pressed: a control that waits beside a name. The chrome's one
/// sanctioned opacity outside the owner paths (DEVELOP.md, "Design
/// tokens"): Rune's `group_opacity` swaps it on the pointer without
/// rebuilding the view. A reveal of 0 or 1, never a dimmed look.
pub(crate) fn under_pointer(e: El) -> El {
    swap_on_pointer(e, true)
}

/// Shown at rest and gone while the pointer is on the nearest hover group:
/// the other of two things in one place, giving way to what
/// [`under_pointer`] brings (a tab's chord hint, under its close).
pub(crate) fn until_pointer(e: El) -> El {
    swap_on_pointer(e, false)
}

/// All or nothing at rest and under the pointer, never a dimmed look;
/// private so a caller names which of the two it means.
fn swap_on_pointer(e: El, under: bool) -> El {
    let (rest, hover) = if under { (0.0, 1.0) } else { (1.0, 0.0) };
    e.group_opacity(rest, hover)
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

/// A tooltip for `el`: what pressing it does, and the chord that does the
/// same from the keyboard. A screen reader hears the same as the control's
/// help ("New Tab (⌘T)"): Rune drops a tooltip that starts with the name.
pub(crate) fn tip(
    map: &crate::keys::Keymap,
    el: El,
    words: impl Into<String>,
    action: crate::keys::Shortcut,
) -> El {
    let words = words.into();
    let el = match map.hint(action) {
        hint if hint.is_empty() => el,
        hint => el
            .description(format!("{words} ({hint})"))
            .shortcut_hint(hint),
    };
    el.help(words).help_keys(map.keycaps(action))
}

/// `on_drag` for a surface floating over panes. Taking the press stops it,
/// and the wheel with it, reaching the pane underneath, without calling the
/// surface a button as `on_press` would.
pub(crate) const fn keep_from_pane(_: &mut Desk, _: &mut rune::Drag, _: &mut rune::Tx) {}

#[cfg(test)]
mod tests;
