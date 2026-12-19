//! How a navigation page comes and goes: Sessions drifts in over the
//! frost from the left edge it is pulled from and swiped back to; a sheet
//! rises from below and is swiped down. A finger swiping one moves it
//! through the phone's live dismissal values.
use rune::{El, el, row};

use super::{Desk, Look, Page};
use crate::desk::phone::dismiss::Away;
use crate::ui::Cover;
use crate::ui::phone::motion;
use crate::ui::tokens::{GlassSurface, Tokens};

/// The page in the layer that comes and goes: it enters and leaves the way
/// it is swiped away and follows a finger swiping it. Sessions drifts in
/// from the left edge it came from, ahead of its frost; a sheet rises
/// whole from below under its grabber. Each page has its own layer, so one
/// giving way to another (the switcher's All sessions) plays both: the
/// sheet lowers as the drawer comes in. Under Reduce Motion it lands at
/// once.
pub(super) fn layer(desk: &Desk, page_el: El, page: Page, top: f32, p: &Look) -> El {
    let (away, layer) = if page == Page::Sessions {
        // Over a sheet it replaces (the switcher's All sessions), which
        // lowers under the frost rather than across the list.
        let layer = el()
            .transition(motion_of(page, p))
            .paint_order(OVER_LEAVING);
        (Away::Sessions, layer.child(page_el))
    } else {
        let sheet = el()
            .transition(motion_of(page, p))
            .child(page_el)
            .child(crate::ui::phone::sheet::grabber(top, p));
        (Away::Sheet(page), sheet)
    };
    let layer = layer.key(layer_key(page)).cover();
    crate::ui::phone::swipeable(desk, layer, away, p)
}

/// How `page`'s layer comes and goes. Sessions drifts in from the left
/// edge, the list going ahead of its frost, which clears after it; every
/// other page rises as a sheet.
fn motion_of(page: Page, p: &Look) -> rune::Transition {
    if page != Page::Sessions {
        return motion::sheet(p);
    }
    motion::drift(list_springs(p), p)
}

/// An open page's modal frame: its key, and how it leaves, taking its
/// layer and the dock it owns with it as the layer would leave.
pub(super) fn modal_motion(page: Page, p: &Look) -> (String, rune::Transition) {
    (format!("{}-modal", layer_key(page)), motion_of(page, p))
}

/// Where an open page's modal frame paints among the phone's frames:
/// Sessions over a page leaving as it comes in, as its layer does.
pub(super) fn frame_order(page: Page) -> i16 {
    let over = if page == Page::Sessions {
        OVER_LEAVING
    } else {
        0
    };
    crate::ui::phone::FRONT + over
}

/// Where Sessions and its frost paint among the phone's surfaces: over a
/// page leaving as they come in, which Rune otherwise paints over them
/// where it stood. Nothing else is open beside them.
const OVER_LEAVING: i16 = 1;

/// Where Sessions' frame paints at most; what opens over it paints there too.
pub(in crate::ui) const OVER: i16 = crate::ui::phone::FRONT + OVER_LEAVING;

/// The key of `page`'s layer: what moves as it comes, goes and is swiped.
const fn layer_key(page: Page) -> &'static str {
    match page {
        Page::Sessions => "phone-navigation-layer",
        Page::Actions => "phone-actions-layer",
        Page::Switcher => "phone-switcher-layer",
    }
}

/// Sessions comes in from the left edge, where the thumb pulls it from, as
/// frost rather than a sliding panel: the terminal blurs in place under
/// [`frost`] (the phone's one blur) while the list drifts a short way in
/// behind the finger and sharpens. A let-go pull or a close fades it back
/// off, and a swipe toward that edge takes it. Pane actions is one
/// glass page. Opaque where glass may not draw.
///
/// The pull moves through the phone's live values
/// ([`crate::desk::phone::follow::Follow`]), so a move paints without a
/// rebuild; at rest they are whole, and an opening by its control plays
/// the layer's own drift.
pub(super) fn drawer(desk: &Desk, sheet: El, page: Page, p: &Look) -> El {
    if page != Page::Sessions {
        return glass(sheet, p);
    }
    let Some(phone) = desk.phone.as_ref() else {
        return sheet;
    };
    let follow = &phone.follow;
    let spring = p.motion.drawer.enter;
    // The list trails the frost, so it reads once the glass has come up
    // behind it rather than as text floating on the terminal: its share
    // shown, twice over.
    let sheet = sheet
        .live_offset(follow.drift.smooth(spring))
        .live_opacity(follow.shown.smooth(spring));
    el().cover()
        .live_opacity(follow.shown.smooth(spring))
        .child(sheet)
}

/// The frost Sessions comes up on: the whole terminal blurred in place.
/// Under a pulling finger it thickens, from clear to whole by the point a
/// lift opens, so the terminal never shows crisp through the list. A
/// sibling under the list, never inside a layer that fades as one, which
/// would flatten what it blurs.
pub(in crate::ui) fn frost(desk: &Desk) -> Option<El> {
    let phone = desk.phone.as_ref()?;
    let pull = phone.swipe.pull.filter(|_| desk.phone_page().is_none());
    let page = desk.phone_page().or_else(|| pull.map(|_| Page::Sessions))?;
    if page != Page::Sessions {
        return None;
    }
    let p = &crate::ui::phone::page_look(desk);
    let frost = p.glass_panel(
        el().key("phone-drawer-frost").cover(),
        GlassSurface::PhoneBar,
        p.glass_tint_layer(),
        p.roles.layer.ground,
    );
    // A swipe toward the edge leaves it whole while the list goes, and it
    // clears on a longer exit than the list's, so the terminal never shows
    // crisp through a fading list (the dismiss motion sidecars' frost and
    // list opacities).
    Some(
        frost
            .live_opacity(phone.follow.frost.smooth(p.motion.drawer.enter))
            .transition(crate::ui::motion::fade_on(frost_springs(p), p))
            .paint_order(OVER_LEAVING)
            .inert()
            .a11y_hidden(),
    )
}
/// Sessions' list leaves on a control's quick exit, well inside the
/// drawer's, so it is gone before the frost under it clears.
fn list_springs(p: &Look) -> rune::SpringPair {
    crate::ui::motion::pair(p.motion.drawer.enter, p.motion.control.exit)
}

/// The frost clears on the drawer's longer entrance spring, so the terminal
/// never shows crisp through a list still on screen.
fn frost_springs(p: &Look) -> rune::SpringPair {
    crate::ui::motion::pair(p.motion.drawer.enter, p.motion.drawer.enter)
}

/// Every full phone page's header (Sessions, Pane actions, the Inbox,
/// Settings): `leading` (Settings' back), its `title` on the page margin,
/// and `close` last, a 44-point round ✕ standing
/// exactly where the terminal's ⋯ stood, so the control that opened a page
/// is the one that closes it. The row is the top bar's slot tall, so what
/// follows starts where the terminal did. A title that wraps grows the row
/// downward and never moves the close. A sheet's grabber is drawn by its
/// layer, out of flow, over the row's middle; under one (`grabber`) the
/// title moves down as its type grows, so it never runs under it.
pub(in crate::ui) fn page_header(
    leading: Option<El>,
    title: El,
    close: El,
    grabber: bool,
    p: &Tokens,
) -> El {
    let s = &p.space;
    let drop = if grabber {
        crate::ui::phone::sheet::below_grabber(p)
    } else {
        0.0
    };
    row()
        .w_full()
        .pl(crate::ui::tokens::phone::page_margin())
        // The top bar's own trailing margin, which ⋯ ends on.
        .pr(s.s3)
        .pb(s.s1)
        .gap(s.s2)
        .items_start()
        .children(leading)
        .child(
            // Keyed, so a leading control coming or going (Settings'
            // back) leaves the title where it is to fade through, rather
            // than mounting a second header beside the leaving one.
            row()
                .key("phone-page-title")
                .grow(1.0)
                .min_w(0.0)
                .min_h(s.touch_min + drop)
                .pt(drop)
                .items_center()
                .child(title.min_w(0.0).shrink()),
        )
        .child(close)
}

fn glass(panel: El, p: &Look) -> El {
    p.glass_panel(
        panel,
        GlassSurface::PhoneBar,
        p.glass_tint_layer(),
        p.roles.layer.ground,
    )
}
