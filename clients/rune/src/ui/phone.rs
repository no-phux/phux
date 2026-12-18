//! The phone form: a live terminal with touch chrome outside its viewport:
//! a top bar, tabs, accessory bar and keyboard. `UIKit`
//! owns the native safe areas and keyboard; the desktop preview draws its
//! own substitutes (see `clients/rune/MOBILE_GAPS.md`).
//!
//! Controls keep `space.touch_min` targets on opaque chrome. Navigation
//! can spend one backdrop blur on its ground; on the native iOS host the
//! floating controls can use `UIKit`'s own Liquid Glass ([`hosted`]).

use std::ops::Deref;
use std::rc::Rc;

use rune::{Color, Cx, El, col, el};

use super::tokens::phone::{self as form, Scale};
use super::tokens::{Paint, Tokens};
use super::{icons, news, overlay, panes, status};
use crate::desk::Desk;
use crate::desk::phone::Phone;
use crate::desk::phone::navigation::Page;
use crate::mobile::Control;

mod accessory;
mod bars;
mod composer;
mod find;
mod frames;
mod keyboard;
pub(super) mod motion;
pub(super) mod navigation;
mod riding;
pub(super) mod sheet;
mod swipeable;
use accessory::accessory;
use bars::top_bar;
pub(in crate::ui) use frames::{FRONT, frame, scrim_frame};
use frames::{surfaces, tab_dock};
use keyboard::keyboard;
pub(in crate::ui) use swipeable::{lifts_with_swipe, swipeable};

/// What the phone styles with: the phone form's tokens for a ground, its
/// own type roles in [`Tokens::phone`] at the reported text size. Reads
/// as its [`Tokens`].
pub(super) struct Look {
    t: Rc<Tokens>,
}

impl Look {
    const fn new(t: Rc<Tokens>) -> Self {
        Self { t }
    }

    /// A round touch target's diameter.
    pub(super) fn round(&self) -> f32 {
        self.space.touch_min
    }
}

impl Deref for Look {
    type Target = Tokens;
    fn deref(&self) -> &Tokens {
        &self.t
    }
}

/// The room the top bar takes in the screen: its capsule row and the gap
/// it leaves under it. While Settings is open the bar's slot keeps this
/// room, so the stage under the page never moves, and the page reaches up
/// over it.
pub(super) fn top_bar_slot() -> f32 {
    let s = phux_design::tokens::SPACE;
    s.touch_min + s.s1
}

/// The top bar's capsule and the gap under it: where a banner starts.
pub(super) fn top_bar_height() -> f32 {
    top_bar_slot() + phux_design::tokens::SPACE.s2
}

pub(super) fn view(desk: &Desk, cx: &mut Cx<Desk>) -> El {
    form::observe(cx);
    // This run notes the native controls it lays out afresh.
    if let Some(native) = desk.native.as_ref().filter(|_| desk.native_chrome()) {
        native.controls.borrow_mut().clear();
    }
    riding::follow_system_keyboard(desk, cx);
    let p = page_look(desk);
    let fallback = Phone::default();
    let phone = desk.phone.as_ref().unwrap_or(&fallback);
    let ride = |e: El| riding::ride(e, phone);
    // The controls beside the terminal, which may not have taken a newly
    // chosen theme yet: their ink contrasts with the ground actually drawn.
    let drawn = ground_look(desk);
    let controls = if desk.settings_open || desk.phone_page().is_some() {
        &p
    } else {
        &drawn
    };
    // The window wired the system appearance's tokens; the phone's surfaces
    // take the theme's or the ground's mode, so its ink and ring follow.
    cx.foreground(p.roles.text.text.paint());
    cx.caption_color(p.roles.text.text.paint());
    let ring = p.space.focus_ring;
    cx.focus_ring(ring.width, ring.offset, p.roles.border.focus.paint());
    let stage = phone_stage(desk, &p, cx);
    let top = top_inset(desk, &p, cx);
    // Settings covers the bar's slot rather than taking it, so the stage
    // and the terminal leaving or coming back in it stand still.
    let top_bar = if desk.settings_open {
        el().key("phone-top-slot")
            .w_full()
            .h(top_bar_slot().max(phone.top_bar_h))
    } else {
        returning(top_bar(desk, controls), desk)
    };
    let screen = col()
        .key("phone-screen")
        .w_full()
        .h_full()
        .pt(top)
        .child(top_bar)
        .child(stage)
        // What docks on the keyboard rides its edge as it moves.
        .children(composer::view(desk, controls).map(ride))
        // Find docks over the key bar, out of the terminal it searches.
        .children((!desk.settings_open).then(|| find::view(desk, controls)).flatten().map(ride));
    let fill = edge_fill(desk, &p);
    let (floating, mut frames) = surfaces(desk, &p, top, cx);
    let content = overlays(
        above_leaving(
            el().h(0.0).grow(1.0).w_full().min_h(0.0).child(screen),
            desk,
        ),
        floating,
        desk,
        &p,
    );
    // The key bar and the drawn keyboard, outside the content's measured
    // viewport. A modal leaves only its own subtree live, so the top modal
    // owns the dock its fields are typed with: its frame ends with it,
    // where the dock stands. The background keeps its own copy, so nothing
    // behind the modal moves, inert with the terminal it serves. Each copy
    // is built afresh: what one strip's scroll drives is its own.
    let dock = || keyboard_dock(desk, phone, controls);
    let idle_focus = || {
        desk.native.is_some().then(|| {
            super::questions::retirement_target(
                el().absolute(0.0, 0.0)
                    .size(p.space.hairline, p.space.hairline)
                    .a11y_hidden(),
                crate::desk::native_input::IDLE_FIELD_FOCUS,
            )
        })
    };
    // Sessions a finger still pulls in stands in its frame but is no modal
    // yet: the background keeps the dock, and the idle focus, until it opens.
    let pulled = desk.phone_pulling() && desk.phone_page().is_none();
    let owned = (!pulled).then(|| frames.pop()).flatten().map(|front| {
        // It stands where the background's already is: it arrives whole.
        front
            .child(dock().instant_entrances())
            .children(idle_focus())
    });
    // The background's dock keeps the content's height but is not drawn
    // under the modal's, whose rounded edges would draw twice over it. It
    // shows again at once as the modal goes, under the dock leaving with it.
    // A live value, as a commit's own opacity would ease in.
    let shown = rune::Live::new(if owned.is_some() { 0.0 } else { 1.0 });
    let behind = dock().live_opacity(&shown);
    let idle = owned.is_none().then(idle_focus).flatten();
    let root = col().key("phone").w_full().h_full();
    let root = super::glassed(root, fill, desk.glass(), &p)
        .child(content)
        .children(tab_dock(desk, controls).map(ride))
        .children(frames)
        .children(owned)
        .child(behind)
        .children(idle);
    if crate::desk::native_input::feature_input_allowed(desk) {
        crate::features::overlays(desk, &drawn, cx);
    }
    riding::room(root, phone, fill, riding::system_insets(desk, cx))
}

/// Sessions and Actions own their search keyboards; Settings keeps the
/// accessory only while its search field has focus.
fn accessory_visible(desk: &Desk, phone: &Phone) -> bool {
    if desk.phone_page().is_some() {
        return false;
    }
    if crate::features::inline_phone_keyboard_controls(desk) {
        return false;
    }
    match desk.native {
        // It rides a lowering keyboard out rather than leaving it bare.
        Some(_) if phone.ride.lowering() => true,
        // Preserve main's distinction between iOS's short hardware-keyboard
        // shortcuts strip and a full software keyboard needing our controls.
        Some(_) if desk.hardware_keys_only() => false,
        Some(_) if crate::desk::native_input::editing(desk) => {
            crate::desk::native_input::field_focused(desk)
        }
        Some(_) => desk.phone_typing(),
        None => desk.phone_keyboard_visible(),
    }
}

/// Build each surface's dock afresh so its strip has its own scroll state.
fn keyboard_dock(desk: &Desk, phone: &Phone, controls: &Look) -> El {
    riding::dock(phone)
        .children(accessory_visible(desk, phone).then(|| accessory(desk, phone, controls)))
        .children(
            desk.native
                .is_none()
                .then(|| keyboard(phone, desk.phone_keyboard_visible(), controls)),
        )
}

/// The terminal's own ground runs under everything, as on a phone. Before
/// a terminal is on screen, use the same theme the runtime will give its
/// first frame. A program may supply its own background once it arrives.
pub(super) fn terminal_ground(desk: &Desk) -> Color {
    let frame = desk
        .connection
        .client
        .as_ref()
        .zip(desk.connection.shown.as_ref())
        .and_then(|(client, shown)| client.acquire_view(shown.view?));
    frame.map_or_else(
        || {
            let [r, g, b] = desk.terminal_theme().background;
            crate::grid::color(phux_client_runtime::publication::Rgb { r, g, b })
        },
        |frame| crate::grid::background(&frame),
    )
}

/// A phone shows one surface at a time, so its sheets and pages take the
/// chosen theme's tokens, or with none the terminal ground's mode, never
/// the system appearance: a light-mode phone would otherwise open white
/// sheets over a dark terminal. Pages are free of the grid's text cap.
pub(super) fn page_look(desk: &Desk) -> Look {
    Look::new(page_tokens(desk))
}

/// [`page_look`]'s tokens, also the handset shell's.
pub(crate) fn page_tokens(desk: &Desk) -> Rc<Tokens> {
    let theme = desk.theme();
    let dark = theme.map_or_else(|| Tokens::dark_ground(terminal_ground(desk)), |t| t.dark);
    Tokens::for_phone(desk, dark, theme, Scale::Free)
}

/// The controls beside the terminal: their mode is the ground's, so they
/// read on the terminal they sit beside; a theme of that mode colours
/// them. Capped beside the grid.
pub(super) fn ground_look(desk: &Desk) -> Look {
    let dark = Tokens::dark_ground(terminal_ground(desk));
    Look::new(Tokens::for_phone(
        desk,
        dark,
        desk.theme(),
        Scale::GridCapped,
    ))
}

/// The screen's content, painted over the key bar while Settings comes or
/// goes: the bar it replaces fades where it stood, under the page sliding
/// over it, never over it. They never overlap otherwise.
fn above_leaving(content: El, desk: &Desk) -> El {
    if desk.settings_settling() {
        content.paint_order(1)
    } else {
        content
    }
}

fn edge_fill(desk: &Desk, p: &Look) -> Color {
    if desk.settings_open {
        return p.roles.layer.raised.paint();
    }
    match desk.phone_page() {
        // The switcher is opaque. Only the drawer and Actions use the
        // navigation tint; continuing it outside the switcher leaves a seam.
        Some(Page::Sessions | Page::Actions) => {
            let tint = p.glass_tint_layer();
            if p.glass(super::tokens::GlassSurface::PhoneBar, tint)
                .is_some()
            {
                tint.paint()
            } else {
                p.roles.layer.ground.paint()
            }
        }
        Some(Page::Switcher) => p.roles.layer.ground.paint(),
        None => terminal_ground(desk),
    }
}

/// The phone's edge colour, for a native host to continue under the status
/// bar and home indicator it keeps outside the surface.
pub(crate) fn edge_color(desk: &Desk) -> Color {
    edge_fill(desk, &page_look(desk))
}

/// The banner, the surfaces that are not modals (the frost and a pulled
/// drawer), then the kit's overlays (menus, selects, toasts) this run
/// built, all inside the content box. The window root's kit layer is then
/// empty on the phone.
fn overlays(root: El, floating: Vec<El>, desk: &Desk, ink: &Tokens) -> El {
    root.children(status::banner(desk, ink))
        .children(floating)
        .children(super::KIT_LAYER.with_borrow_mut(std::mem::take))
}

fn top_inset(desk: &Desk, p: &Look, cx: &Cx<Desk>) -> f32 {
    // Native UIKit already constrains the surface to its safe area. On a
    // desktop, traffic lights occupy the simulated status bar's place.
    if desk.native.is_some() {
        0.0
    } else if cx.titlebar_inset() > 0.0 {
        p.space.titlebar_h
    } else {
        p.space.s3
    }
}

/// What Settings uncovers as it goes: already there, whole and where it
/// settles, under the page sliding off it, never growing or fading in
/// behind it.
fn returning(e: El, desk: &Desk) -> El {
    if desk.settings_settling() && !desk.settings_open {
        e.transition(rune::Transition::none()).instant_changes()
    } else {
        e
    }
}

/// The terminal and what paints over it. While Settings comes or goes,
/// the stage lands where it goes at once
/// (the bar's slot holds its top), so only the page moves.
fn phone_stage(desk: &Desk, p: &Look, cx: &Cx<Desk>) -> El {
    let stage = col().key("phone-stage");
    let stage = if desk.settings_settling() {
        // Over the top bar it replaces, too, as that fades where it stood.
        stage.motion(rune::Spring::NONE).paint_order(1)
    } else {
        stage
    };
    // Settings is a modal of its own, in its frame (`frames::settings_frame`),
    // over the room it leaves here; its notices go with it.
    if desk.settings_open {
        return stage
            .grow(1.0)
            .w_full()
            .min_h(0.0)
            .min_w(0.0)
            .child(el().key("phone-settings-room").w_full().grow(1.0));
    }
    stage
        .grow(1.0)
        .w_full()
        .min_h(0.0)
        .min_w(0.0)
        .child(returning(panes::view(desk, p, cx), desk))
        .children(notices(desk, p))
}

/// The confirm bar and the front notice, over whatever the stage shows.
fn notices(desk: &Desk, p: &Look) -> impl Iterator<Item = El> {
    // Over the key bar, they ride the keyboard with it.
    let over = |e: El| match &desk.phone {
        Some(phone) => riding::ride(e.paint_order(2), phone),
        None => e.paint_order(2),
    };
    (status::confirm_bar(desk, p).map(over).into_iter()).chain(overlay::toast(desk, p).map(over))
}

/// Opaque phone chrome: one continuous face with a quiet edge, stronger
/// when the system asks for increased contrast.
pub(super) fn surface(e: El, p: &Tokens) -> El {
    let border = if p.increased_contrast || p.forced {
        p.roles.border.control
    } else {
        p.roles.border.muted
    };
    e.continuous_corners()
        .fill(p.roles.layer.raised.paint())
        .border(p.space.hairline, border.paint())
}

/// A touch control's hover (an iPad pointer) and press washes, and the
/// pointer.
pub(super) fn touchable(e: El, p: &Tokens) -> El {
    super::Pressable::pressable(e.continuous_corners(), p)
}

/// Whether the floating controls are the system's Liquid Glass: on the
/// native host, wherever glass may draw at all (§1.9). Under increased
/// contrast, Reduce Transparency or forced colours Rune paints them opaque,
/// as on every other host. The phone has no Glass slider (`Desk::glass`
/// is the desktop's), so the setting is the system's.
pub(super) fn native_glass(desk: &Desk, p: &Tokens) -> bool {
    desk.native_chrome() && p.glass_allowed()
}

/// `placeholder`, an empty labelled box with the control's key and size,
/// noted for the native host to draw as `control` (see
/// [`crate::mobile::Control`]). The caller keeps its press and state on
/// the box, so a native tap and Rune's accessibility press run the same
/// handler. Rune's accessibility node stays: it is not iOS `VoiceOver`'s
/// (the `UIKit` control is), so nothing is announced twice.
pub(super) fn hosted(desk: &Desk, placeholder: El, control: crate::mobile::Control) -> El {
    if let Some(native) = desk.native.as_ref().filter(|_| desk.native_chrome()) {
        let mut controls = native.controls.borrow_mut();
        // A modal's dock and the one behind it are built alike: one control.
        if !controls.iter().any(|noted| noted.key == control.key) {
            controls.push(control);
        }
    }
    placeholder
}

/// Settings' page, which a swipe in from the leading edge takes at its
/// top level. Deeper, the level it shows is what the swipe slides
/// ([`settings_level`]), so the page stays.
pub(in crate::ui) fn settings_page(desk: &Desk, page: El, p: &Tokens) -> El {
    if desk.settings_ui.category.is_some() {
        return page;
    }
    swipeable(desk, page, crate::desk::phone::dismiss::Away::Settings, p)
}

/// An open Settings level, which a swipe in from the leading edge slides
/// off the list it covers: whole and opaque, never fading, as a system
/// navigation stack's level goes.
pub(in crate::ui) fn settings_level(desk: &Desk, level: El, p: &Tokens) -> El {
    let away = crate::desk::phone::dismiss::Away::Settings;
    let Some(phone) = desk.phone.as_ref().filter(|_| desk.swipes(away)) else {
        return level;
    };
    level.live_offset(phone.dismiss.shift.smooth(p.motion.drawer.enter))
}

/// A list a downward swipe defers to until it is at its top: it reports
/// its offset live, so scrolling it runs no view.
pub(in crate::ui) fn swipe_list(
    desk: &Desk,
    list: El,
    away: crate::desk::phone::dismiss::Away,
) -> El {
    match desk.phone.as_ref() {
        Some(phone) => list.on_scroll_offset(phone.dismiss.follow_list(away)),
        None => list,
    }
}

/// A floating round symbol button with an optional dot (`badge`): native
/// Liquid Glass where [`native_glass`], else an opaque face with `badge`
/// drawn on its upper trailing shoulder.
fn floating_round(
    desk: &Desk,
    key: &str,
    name: &str,
    icon: &'static rune::Icon,
    symbol: &'static str,
    badge: Option<Color>,
    p: &Tokens,
) -> El {
    let ink = p.roles.text.text.paint();
    if !native_glass(desk, p) {
        let dot = (p.space.touch_min - p.space.s4, p.space.s2);
        let face = surface(round_target(key, name, p), p);
        return p
            .key_finish(face)
            .child(glyph(icon, p.icon.grid, ink))
            .children(badge.map(|tone| news::dot(dot, p.space.s2, tone)));
    }
    let control = Control {
        badge,
        ..Control::glass(key, name, symbol, p.dark(), ink)
    };
    glass_capsule(desk, p.space.touch_min, control, p).w(p.space.touch_min)
}

/// A capsule `height` tall that [`hosted`] gives `control`'s Liquid Glass:
/// its box carries the control's key and name; the caller sizes its width
/// and gives it its press.
pub(super) fn glass_capsule(desk: &Desk, height: f32, control: Control, p: &Tokens) -> El {
    let placeholder = el()
        .key(control.key.clone())
        .h(height)
        .radius(p.radius.full)
        .label(control.label.clone());
    hosted(desk, placeholder, control)
}

/// The close every phone sheet and page ends its header with, on its
/// trailing edge: one round ✕, the system's Liquid Glass on the native
/// host as the top bar's buttons are. `name` says what it closes; the
/// caller gives it its press.
pub(in crate::ui) fn close_button(desk: &Desk, key: &str, name: &str, p: &Tokens) -> El {
    floating_round(desk, key, name, &icons::CLOSE, "xmark", None, p)
}

/// Inline actions have the same hit box as floating buttons, with a quiet
/// glyph that doesn't give every row its own raised surface.
pub(in crate::ui) fn inline_button(
    desk: &Desk,
    key: &str,
    name: &str,
    icon: &'static rune::Icon,
    p: &Tokens,
) -> El {
    let target = round_target(key, name, p)
        .child(glyph(icon, p.icon.grid, p.roles.text.dim.paint()).a11y_hidden());
    hosted(desk, target, Control::painted(key, name, true))
}

/// The 44-point round target, also used on shared control faces.
fn round_target(key: &str, name: &str, p: &Tokens) -> El {
    touchable(
        el().key(key)
            .size(p.space.touch_min, p.space.touch_min)
            .radius(p.radius.full)
            .center(),
        p,
    )
    .label(name.to_owned())
}

pub(super) fn glyph(icon: &'static rune::Icon, size: f32, color: Color) -> El {
    rune::icon(icon, size).color(color)
}

#[cfg(test)]
mod tests;
