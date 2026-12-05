//! The accessory bar: Commands, a scrolling strip of the keys a terminal
//! needs that a phone keyboard buries, and a pinned keyboard toggle and
//! Return (or Done while the system keyboard edits a field).
//! The pad joins the strip when editing or making room for large text.
//! Every key is a full touch target.

use crate::ui::tokens::Voice;
use rune::{Color, Cursor, El, Key, Live, col, el, row, text};

use super::{Look, glyph, icons, surface, touchable};
use crate::desk::Desk;
use crate::desk::phone::{Latch, Phone, Soft};
use crate::keys::Shortcut;
use crate::ui::tokens::Paint;

/// A key on the accessory bar's strip, a full touch target. The strip
/// scrolls instead of squeezing its keys; at this width the sixth peeks in
/// to say so.
fn chip(key: String, name: &'static str, label: &'static str, lit: bool, p: &Look) -> El {
    let (fill, ink) = if lit {
        (
            p.roles.accent.accent.paint(),
            p.roles.accent.on_accent.paint(),
        )
    } else {
        (Color::TRANSPARENT, p.roles.text.text.paint())
    };
    let chip = el()
        .key(key)
        .min_w(p.round())
        .min_h(p.round())
        .px(p.space.s2)
        .py(p.space.s1)
        .radius(p.radius.full)
        .center()
        .fill(fill)
        .motion(p.motion.control.enter)
        .label(name)
        .child(text(label).font(p.phone.lead.medium()).color(ink));
    touchable(chip, p)
}

/// What a terminal needs that a phone keyboard buries or lacks, in the
/// order it is reached for; the strip scrolls sideways through them.
const TYPED: [(&str, &str, char); 4] = [
    ("|", "Pipe", '|'),
    ("~", "Tilde", '~'),
    ("/", "Slash", '/'),
    ("-", "Hyphen", '-'),
];

fn strip(
    desk: &Desk,
    phone: &Phone,
    native_field: bool,
    composer: bool,
    pinned: [Option<El>; 2],
    enter: Option<El>,
    p: &Look,
) -> El {
    let send = |label: &'static str, name: &'static str, key: Key| {
        chip(format!("phone-key-{name}"), name, label, false, p)
            .on_press_tx(move |d: &mut Desk, tx| d.soft(&Soft::Key(key.clone()), tx))
    };
    let latch = |latch: Latch, label: &'static str, name: &'static str| {
        chip(
            format!("phone-latch-{name}"),
            name,
            label,
            phone.latched(latch),
            p,
        )
        .on_press(move |d: &mut Desk| d.toggle_latch(latch))
    };
    let strip = row()
        .key("phone-strip")
        .w_full()
        .min_w(0.0)
        .min_h(p.round())
        .radius(p.radius.full)
        .items_center()
        .scroll_x()
        .description("Swipe sideways for more keys")
        // Keys past the edge fade out instead of being cut in half.
        .scroll_edge_fade(p.space.s5)
        .children(enter)
        .child(send("esc", "Escape", Key::Escape))
        .child(send("⇥", "Tab", Key::Tab));
    // A field being edited by the system keyboard takes neither chords nor
    // terminal keys.
    if native_field {
        let strip = if composer {
            strip
                .child(send("←", "Left", Key::Left))
                .child(send("→", "Right", Key::Right))
        } else {
            strip
        };
        return key_rail(strip.children(pinned.into_iter().flatten()), p);
    }
    let interrupt = chip("phone-key-Interrupt".into(), "Control C", "⌃C", false, p)
        .on_press_tx(|d: &mut Desk, tx| d.soft_chord('c', tx));
    let paste = chip("phone-key-Paste".into(), "Paste", "Paste", false, p)
        .on_press_tx(|d: &mut Desk, tx| d.shortcut(Shortcut::Paste, tx));
    let strip = strip
        .child(latch(Latch::Ctrl, "⌃", "Control"))
        .child(latch(Latch::Alt, "⌥", "Option"))
        .child(latch(Latch::Shift, "⇧", "Shift"))
        .child(interrupt)
        .children(
            desk.settings
                .accessory_navigation
                .then(|| navigation_keys(p)),
        )
        .children(
            TYPED
                .into_iter()
                .filter(|_| desk.settings.accessory_symbols)
                .map(|(label, name, typed)| {
                    chip(format!("phone-key-{name}"), name, label, false, p)
                        .on_press_tx(move |d: &mut Desk, tx| d.soft(&Soft::Char(typed), tx))
                }),
        )
        .child(paste)
        .children(pinned.into_iter().flatten());
    key_rail(strip, p)
}

/// Optional individual navigation keys live in the scrollable middle;
/// the drag pad never competes with their horizontal scrolling gesture.
fn navigation_keys(p: &Look) -> El {
    row().items_center().children(
        [
            ("←", "Left", Key::Left),
            ("↓", "Down", Key::Down),
            ("↑", "Up", Key::Up),
            ("→", "Right", Key::Right),
            ("Home", "Home", Key::Home),
            ("End", "End", Key::End),
            ("PgUp", "Page Up", Key::PageUp),
            ("PgDn", "Page Down", Key::PageDown),
        ]
        .map(|(label, name, key)| {
            chip(format!("phone-key-{name}"), name, label, false, p)
                .on_press_tx(move |d: &mut Desk, tx| d.soft(&Soft::Key(key.clone()), tx))
        }),
    )
}

/// A persistent overflow cue in the bar's existing bottom inset. It is a
/// noninteractive indicator, not a tiny extra touch target over a key.
/// Live scroll geometry updates it without rebuilding the field or its bar.
fn key_rail(strip: El, p: &Look) -> El {
    let track = Live::new([0.0; 4]);
    let thumb = Live::new([0.0; 4]);
    let shown = Live::new(0.0);
    let (at_track, at_thumb, at_shown) = (track.clone(), thumb.clone(), shown.clone());
    // Inset from the scrolling strip's ends.
    let (inset, height, track_height, slot, minimum) = (
        p.space.s5,
        p.space.s1,
        p.space.hairline,
        p.space.s2,
        p.space.s6,
    );
    let strip = strip.on_scroll_offset(move |at| {
        // As Rune's own scroller does: follow this frame, not a spring's
        // destination width, while keeping the logical scroll range.
        let viewport = at.drawn[0];
        let width = (viewport - 2.0 * inset).max(0.0);
        let content = (viewport + at.max[0]).max(1.0);
        let length = (width * viewport / content).clamp(minimum.min(width), width);
        let fraction = (at.offset[0] / at.max[0].max(1.0)).clamp(0.0, 1.0);
        let y = (slot - height) / 2.0;
        at_track.set([inset, (slot - track_height) / 2.0, width, track_height]);
        at_thumb.set([inset + (width - length) * fraction, y, length, height]);
        at_shown.set(if at.max[0] > 0.5 { 1.0 } else { 0.0 });
    });
    // Pinned along the strip's own bottom edge: the cue costs no height.
    let cue = el()
        .key("phone-strip-cue")
        .pin(Some(0.0), None, Some(0.0), Some(0.0))
        .h(slot)
        .inert()
        .a11y_hidden()
        .live_opacity(&shown)
        .child(
            el().key("phone-strip-track")
                .absolute(0.0, 0.0)
                .live_rect(&track)
                .radius(p.radius.full)
                .fill(p.roles.border.base.paint()),
        )
        .child(
            el().key("phone-strip-thumb")
                .absolute(0.0, 0.0)
                .live_rect(&thumb)
                .radius(p.radius.full)
                .fill(p.roles.text.dim.paint()),
        );
    col()
        .key("phone-strip-rail")
        .grow(1.0)
        .min_w(0.0)
        .child(strip)
        .child(cue)
}

pub(super) fn accessory(desk: &Desk, phone: &Phone, p: &Look) -> El {
    let s = &p.space;
    let native_field = desk.native.is_some() && crate::desk::native_input::editing(desk);
    let composing = desk.active_composer().is_some();
    let ink = p.roles.text.text.paint();
    let pad = touchable(
        el().key("phone-pad")
            .min_w(p.round())
            .min_h(p.round())
            .radius(p.radius.full)
            .center(),
        p,
    )
    .cursor(Cursor::Grab)
    .label("Arrow keys: drag")
    .touch_drags_at_once()
    .on_drag(|d: &mut Desk, drag, tx| d.pad_drag(drag.phase, drag.dx, drag.dy, tx))
    .child(glyph(&icons::PAD, p.icon.size.lg, ink));
    // Reserve the complete Done label, not a 44-point fragment of it.
    // Moving the pad into the strip leaves enough room to reveal every
    // field key, even on a small phone at the largest text size. Its
    // immediate drag capture still owns arrows rather than strip scrolling.
    let scrolling_pad =
        native_field || p.type_scale >= crate::ui::tokens::layout::PHONE.stacked_title_scale;
    // Only a native host has photos and files to attach, and only a
    // terminal takes them. It ends the strip beside Paste, so the pinned
    // pair keeps room for Return on the narrowest phone.
    let clip = attachment(desk, native_field, p);
    let (strip_pad, pair_pad) = if scrolling_pad || !desk.settings.pin_arrows {
        ([clip, Some(pad)], None)
    } else {
        ([clip, None], Some(pad))
    };
    // Return stays pinned under the right thumb unless the largest text
    // leaves no room beside it: then it leads the strip, first in view.
    // The native host's system keyboard has its own return right below,
    // so while it shows the strip keeps that width for its keys.
    let system_return = desk.native.is_some() && desk.phone_keyboard_visible();
    let enter = (!native_field && !system_return).then(|| return_key(desk, p));
    let (strip_enter, pair_enter) = if scrolling_pad {
        (enter, None)
    } else {
        (None, enter)
    };
    let pair = row()
        .key("phone-pair")
        .items_center()
        .children(pair_pad)
        .child(keyboard_control(desk, native_field, p))
        .children(pair_enter);
    let leading = leading_tools(desk, p);
    // The pinned tools and the scroller share one backing. Their spacing
    // and widths (including the room reserved for large Done) stay intact.
    let keys = row()
        .w_full()
        .gap(s.s2)
        .items_center()
        .radius(p.radius.full)
        .child(leading)
        .child(strip(
            desk,
            phone,
            native_field,
            composing,
            strip_pad,
            strip_enter,
            p,
        ))
        .child(pair);
    row()
        .key("phone-accessory")
        .preserve_focus_on_press(true)
        .w_full()
        .px(s.s2)
        .items_center()
        .pb(s.s1)
        .child(surface(keys, p))
}

fn leading_tools(desk: &Desk, p: &Look) -> El {
    let s = &p.space;
    let ink = p.roles.text.text.paint();
    let command = touchable(
        el().key("phone-command")
            .min_w(p.round())
            .min_h(p.round())
            .px(s.s2)
            .py(s.s1)
            .radius(p.radius.full)
            .center(),
        p,
    )
    .label(if desk.settings_open {
        "Done editing Settings"
    } else {
        "Commands"
    })
    .child(
        text(if desk.settings_open { "✓" } else { "⌘" })
            .font(p.phone.lead.medium())
            .color(ink),
    )
    .on_press_tx(Desk::phone_commands);
    let command = if desk.settings_open {
        command
    } else {
        super::floating_round(
            desk,
            "phone-command",
            "Commands",
            &icons::COMMAND,
            "command",
            None,
            p,
        )
        .on_press_tx(Desk::phone_commands)
    };
    row().items_center().child(command).children(
        desk.composer_owner()
            .is_some()
            .then(|| super::composer::toggle(desk, desk.active_composer().is_some(), p)),
    )
}

/// Return, pinned under the right thumb where a keyboard's return sits,
/// so the one key a terminal reaches for most never scrolls away. A field
/// the system keyboard edits has that keyboard's own return instead.
fn return_key(desk: &Desk, p: &Look) -> El {
    if super::native_glass(desk, p) {
        return super::floating_round(
            desk,
            "phone-key-Enter",
            "Return",
            &icons::RETURN,
            "return",
            None,
            p,
        )
        .on_press_tx(|d: &mut Desk, tx| d.soft(&Soft::Key(Key::Enter), tx));
    }
    let ink = p.roles.text.text.paint();
    touchable(
        el().key("phone-key-Enter")
            .min_w(p.round())
            .min_h(p.round())
            .radius(p.radius.full)
            .center()
            .fill(crate::ui::rows::key_face(p)),
        p,
    )
    .label("Return")
    .on_press_tx(|d: &mut Desk, tx| d.soft(&Soft::Key(Key::Enter), tx))
    .child(glyph(&icons::RETURN, p.icon.size.lg, ink))
}

/// The paperclip: the phone's photos, camera and files, for the agent in
/// this pane. What ⇧⌘O is to a desktop's screenshots.
fn attachment(desk: &Desk, native_field: bool, p: &Look) -> Option<El> {
    if desk.native.is_none() || native_field || desk.settings_open {
        return None;
    }
    Some(
        touchable(
            el().key("phone-attach")
                .min_w(p.round())
                .min_h(p.round())
                .radius(p.radius.full)
                .center(),
            p,
        )
        .label("Attach a photo or file")
        .on_press_tx(|d: &mut Desk, tx| d.shortcut(Shortcut::Screenshot, tx))
        .child(glyph(
            &icons::PAPERCLIP,
            p.icon.size.lg,
            p.roles.text.text.paint(),
        )),
    )
}

fn keyboard_control(desk: &Desk, native_field: bool, p: &Look) -> El {
    let ink = p.roles.text.text.paint();
    if desk.active_composer().is_some() {
        let key = "phone-native-done";
        let label = "Direct terminal keyboard";
        let button = touchable(
            el().key(key)
                .size(p.round(), p.round())
                .radius(p.radius.full)
                .center()
                .label(label)
                .on_press_tx(crate::desk::native_input::done)
                .child(glyph(&icons::KEYBOARD, p.icon.size.lg, ink)),
            p,
        );
        return super::hosted(
            desk,
            button,
            crate::mobile::Control::painted(key, label, true),
        );
    }
    if native_field {
        return touchable(
            el().key("phone-native-done")
                .focusable(true)
                .min_w(p.round())
                .min_h(p.round())
                .px(p.space.s2)
                .py(p.space.s1)
                .radius(p.radius.full)
                .center(),
            p,
        )
        .label("Done editing")
        .on_press_tx(crate::desk::native_input::done)
        .child(text("Done").font(p.phone.label.medium()).color(ink));
    }
    keyboard_toggle(desk, p)
}

fn keyboard_toggle(desk: &Desk, p: &Look) -> El {
    let ink = p.roles.text.text.paint();
    let shown = desk.phone_keyboard_visible();
    if super::native_glass(desk, p) {
        return super::floating_round(
            desk,
            "phone-keyboard-toggle",
            if shown {
                "Hide keyboard"
            } else {
                "Show keyboard"
            },
            &icons::KEYBOARD,
            if shown {
                "keyboard.chevron.compact.down"
            } else {
                "keyboard"
            },
            None,
            p,
        )
        .on_press_tx(Desk::toggle_keyboard);
    }
    touchable(
        el().key("phone-keyboard-toggle")
            .min_w(p.round())
            .min_h(p.round())
            .radius(p.radius.full)
            .center()
            .fill(if shown {
                crate::ui::rows::toggled(p)
            } else {
                Color::TRANSPARENT
            }),
        p,
    )
    .label(if shown {
        "Hide keyboard"
    } else {
        "Show keyboard"
    })
    .on_press_tx(Desk::toggle_keyboard)
    .child(glyph(
        if shown {
            &icons::KEYBOARD
        } else {
            &icons::KEYBOARD_SHOW
        },
        p.icon.size.lg,
        ink,
    ))
}
