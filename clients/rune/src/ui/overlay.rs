//! What floats over the terminals: the find bar, a held-⌘ link's underline,
//! a toast, and, while history is scrolled back, a position rail and a way
//! back to live. Also the overlays' shared pieces: their extents, glass,
//! icon buttons and key hints.

pub(super) use super::tokens::layout::OVERLAY as EXTENTS;
use crate::ui::controls::{Edging, Ground, Surface};
use crate::ui::{CloseAt, close_button};
use phux_design::State;
use phux_protocol::ids::ResourceId;
use rune::{El, TextStyle, Transition, col, el, row, text, text_input};
use rune_kit::toast_stack::{PEEK, ToastEntry, VISIBLE};
use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, ToastRegion};

use super::tokens::{Paint, Tier, Tokens, Voice};
use super::{badge, icons, keep_from_pane};
use crate::desk::notice::ToastInput;
use crate::desk::{Desk, Notice, NoticeKind};
use crate::grid::Metrics;
use crate::host_color::{dot, named};

mod find_case;
mod phone_toast;

pub(super) use super::tokens::GlassSurface as Glass;

/// Exits fade; entries scale up from `enter_scale` on the pop spring.
pub(super) fn pop(t: &Tokens) -> Transition {
    t.enter()
}

/// The held-⌘ link's underline, in grid points: a hairline of the accent's
/// text ink.
pub(super) fn link_underline(desk: &Desk, id: &ResourceId, m: &Metrics, p: &Tokens) -> Vec<El> {
    let t = p;
    let Some((_, link)) = desk.pointer.hover.as_ref().filter(|(t, _)| t == id) else {
        return Vec::new();
    };
    let thick = t.space.hairline;
    let text_ink = t.roles.accent.accent_text.paint();
    link.spans
        .iter()
        .map(|&(row, start, end)| {
            el().absolute(
                f32::from(start) * m.cell_w,
                f32::from(row + 1) * m.cell_h - thick,
            )
            .w(f32::from(end.saturating_sub(start)) * m.cell_w)
            .h(thick)
            .fill(text_ink)
            .inert()
        })
        .collect()
}

/// A shortcut next to its command or answer, in quiet, unboxed type.
pub(super) fn shortcut_text(key: impl Into<String>, t: &Tokens) -> El {
    text(key.into())
        .font(t.ty.caption.medium())
        .color(t.roles.text.dim.paint())
        .a11y_hidden()
}

/// A key and what it does, as a sheet's footer lists them.
pub(crate) fn key_hint(key: &'static str, what: &'static str, t: &Tokens) -> El {
    let cap = row()
        .px(t.space.s1)
        .radius(t.radius.xs)
        .fill(t.roles.layer.raised.paint())
        .a11y_hidden()
        .child(shortcut_text(key, t));
    row()
        .gap(t.space.s1)
        .items_center()
        .child(t.key_finish(cap))
        .child(
            text(what)
                .font(t.ty.caption)
                .color(t.roles.text.dim.paint()),
        )
}

/// The machine a notice is about, when it names one.
fn named_machine<'a>(desk: &'a Desk, text: &str) -> Option<&'a str> {
    let hosts = desk.machines.hosts.iter().map(|host| host.name.as_str());
    named(text, std::iter::once(crate::machines::LOCAL).chain(hosts))
}

/// A notice's words, wrapping; read when it comes, an error at once. An
/// error carries the failed mark beside its words, never colour alone.
pub(super) fn notice_words(notice: &Notice, t: &Tokens) -> El {
    marked(notice, notice_text(notice, t), t.icon.size.sm, t)
}

/// `words`, growing, with an error's failed mark of `size` beside them.
fn marked(notice: &Notice, words: El, size: f32, t: &Tokens) -> El {
    let words = words.grow(1.0).min_w(0.0);
    match notice.kind {
        NoticeKind::Error => row()
            .gap(t.space.icon_gap)
            .items_center()
            .grow(1.0)
            .min_w(0.0)
            .child(badge::mark(t, State::Failed, size).a11y_hidden())
            .child(words),
        NoticeKind::Info | NoticeKind::Tip => words,
    }
}

/// How a notice is announced: an error at once, the rest when quiet.
const fn notice_role(notice: &Notice) -> &'static str {
    match notice.kind {
        NoticeKind::Error => "alert",
        NoticeKind::Info | NoticeKind::Tip => "status",
    }
}

/// The full announcement, shared by the desktop/inbox and scrolling phone.
fn notice_text(notice: &Notice, t: &Tokens) -> El {
    let ink = match notice.kind {
        NoticeKind::Info | NoticeKind::Tip => t.roles.text.dim,
        NoticeKind::Error => t.roles.text.text,
    };
    text(notice.text.clone())
        .role(notice_role(notice))
        .font(t.ty.caption)
        .color(ink.paint())
        .wrap()
}

/// The toasts, bottom left (top on a phone), clear of the live pill, in
/// the kit's notifications region. Each is liquid glass (`Glass::Toast`)
/// that leads with a brief headline over one line of detail. Collapsed,
/// the front one shows with up to two more peeking behind it; the
/// pointer over the stack, or a click that pins it, opens every one of up
/// to [`VISIBLE`] at its own height, detail and all, newest nearest the
/// edge, growing up on the list spring. Timers pause while it is open
/// (`Desk::toasts`). A phone reads one notice at a time inside the stage;
/// its content and actions scroll above the composer. The inbox's footer
/// says the front one instead while the drawer is open.
pub(super) fn toast(desk: &Desk, p: &Tokens) -> Option<El> {
    let t = p;
    if desk.inbox.open {
        return None;
    }
    let toasts = desk.toasts();
    let front = toasts.front()?;
    if desk.phone.is_some() {
        return Some(phone_toast::view(desk, front, t));
    }
    let s = &t.space;
    let open = toasts.expanded();
    let shown: Vec<_> = if open {
        toasts.entries().iter().rev().take(VISIBLE).collect()
    } else {
        vec![front]
    };
    // Newest nearest the desktop's foot.
    // Each toast holds its place by its id, so a new one rises over the
    // one it replaces and an expired one leaves as itself; the rest close
    // up on the list spring.
    let lines = shown.into_iter().rev().map(|entry| {
        let front = entry.id == front.id;
        let card = toast_card(desk, entry, front, open, t);
        let card = if front && !open {
            peeked(card, toasts.entries().len() - 1, t)
        } else {
            card
        };
        row()
            .key(format!("toast-slot-{}", entry.id))
            .w_full()
            .transition(super::motion::toast(t))
            .child(card)
    });
    let stack = col()
        .key("toast-stack")
        .w_full()
        .gap(s.s2)
        .token_motion(t.motion.list.enter)
        .on_hover_change(toast_hover)
        .children(lines);
    let region =
        ToastRegion::new()
            .toast(stack)
            .build(&t.kit)
            .pin(Some(s.s3), None, Some(s.s3), Some(s.s3));
    Some(region)
}

fn toast_hover(desk: &mut Desk, inside: bool, tx: &mut rune::Tx) {
    let input = if inside {
        ToastInput::PointerOver
    } else {
        ToastInput::PointerLeft
    };
    desk.toast_input(input, tx);
}

/// The front toast of a collapsed stack with `behind` more under it: up
/// to two glass edges peek over its top, each a step higher and narrower,
/// so the stack reads as a stack before the pointer opens it. They are
/// glass's tint without a blur of their own; the front one's frosts them.
fn peeked(card: El, behind: usize, t: &Tokens) -> El {
    let s = &t.space;
    let r = t.radius.md;
    let overlay = t.roles.layer.overlay;
    let tint = (t.glass(Glass::Toast, overlay)).map_or_else(|| overlay.paint(), |(_, tint)| tint);
    let peeks = (1..=behind.min(VISIBLE - 1)).rev().map(|k| {
        let k32 = k as f32;
        let inset = k32 * s.s3;
        let peek = el()
            .key(format!("toast-peek-{k}"))
            .pin(Some(inset), Some(-k32 * PEEK), Some(inset), None)
            .h(r * 2.0)
            .transition(super::motion::fade(t))
            .inert()
            .a11y_hidden();
        Surface::new(Tier::Floating)
            .radius(r)
            .ground(Ground::Fill(tint))
            .edge(Edging::Sheen)
            .dress(peek, t)
    });
    // Sized by the card alone: the peeks hang outside its box.
    row()
        .key("toast-front")
        .shrink()
        .max_w(EXTENTS.toast_w)
        .children(peeks)
        .child(card)
}

/// One toast: an error's mark, the machine's dot when it names one, its
/// headline over its detail, its offer and its close. Collapsed, the
/// detail is one line; open, it wraps whole. A click pins the stack open,
/// or lets it go. The front toast keeps the plain keys (`toast`,
/// `toast-offer`, `toast-close`); those behind it add their id.
fn toast_card(desk: &Desk, entry: &ToastEntry<Notice>, front: bool, open: bool, t: &Tokens) -> El {
    let notice = &entry.options;
    let id = entry.id;
    let s = &t.space;
    let key = |base: &str| {
        if front {
            base.to_owned()
        } else {
            format!("{base}-{id}")
        }
    };
    let ground = t.roles.layer.overlay;
    let toast = row()
        .key(key("toast"))
        .on_drag(keep_from_pane)
        .on_press(|d: &mut Desk| d.pin_toasts())
        .cursor(rune::Cursor::Pointer)
        .help(if desk.toasts().pinned() {
            "Click to let go"
        } else {
            "Click to keep open"
        })
        .shrink()
        .max_w(EXTENTS.toast_w)
        .min_h(s.row_h + s.s2)
        .pl(s.s3)
        .pr(s.s1)
        .py(s.s2)
        .gap(s.s2)
        .items_center()
        .continuous_corners()
        // Its slot moves it; becoming the front swaps only its keys.
        .transition(Transition::none())
        .children(named_machine(desk, &notice.text).map(|host| dot(host, s.s2, ground.paint())))
        .child(toast_words(notice, open, t));
    let toast = Surface::new(Tier::Floating)
        .radius(t.radius.lg)
        .ground(Ground::Glass(Glass::Toast, ground))
        .edge(Edging::Sheen)
        .dress(toast, t);
    // An offer a chord also reaches shows that chord's keycaps.
    let chord = (notice.chord).and_then(|c| desk.features.keys.chords(c).into_iter().next());
    let toast = match notice.action {
        Some((label, _)) => toast.child(
            chord
                .map_or_else(
                    || Button::new(label),
                    |c| Button::new(label).shortcut(c).show_shortcut(),
                )
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press(move |d: &mut Desk| d.take_offer_of(id))
                .build(&t.kit)
                .key(key("toast-offer")),
        ),
        None => toast,
    };
    toast.child(close_button(
        key("toast-close"),
        "Dismiss",
        CloseAt::Card,
        t,
        move |d: &mut Desk| d.dismiss_toast(id),
    ))
}

/// A toast's headline over its detail, an error's mark beside them (never
/// colour alone). The headline is the voice, so a reader hears the words
/// instead: the detail carries the announcement, or the headline when the
/// words are brief enough to be their own.
fn toast_words(notice: &Notice, open: bool, t: &Tokens) -> El {
    let r = &t.roles;
    let headline = text(notice.headline().to_owned())
        .font(t.ty.label.semibold())
        .color(r.text.text.paint())
        .truncate();
    let words = match notice.detail() {
        Some(_) => {
            let detail = notice_text(notice, t).color(r.text.dim.paint());
            let detail = if open {
                detail
            } else {
                detail.max_lines(1).truncate()
            };
            col().min_w(0.0).child(headline.a11y_hidden()).child(detail)
        }
        None => col().min_w(0.0).child(headline.role("status")),
    };
    marked(notice, words, t.icon.size.md, t)
}

/// Find is keyed under the stage so a live resize can move it without
/// remounting its editor. Prefer the pane's corner; a tiny pane uses the
/// stage's corner so every control still fits.
pub(super) fn stage_find(desk: &Desk, t: &Tokens) -> Option<El> {
    let id = &desk.connection.find.as_ref()?.terminal;
    // The field can take focus on the first frame, before layout publishes
    // its pane's bounds. Keep the same node mounted when those bounds arrive.
    let [w, h] = desk.pane_area(id).unwrap_or_default();
    let s = &t.space;
    if w < EXTENTS.find_min_w + s.s2 || h < s.s16 {
        // The same anchor as a roomy pane's, so the field is never
        // remounted (losing its focus) as the pane crosses this width.
        let bar = find_panel(desk, id, EXTENTS.find_inline_w, t)?;
        let anchor = el()
            .key("find-anchor")
            .pin(None, Some(s.s2), Some(s.s2), None)
            .w(EXTENTS.find_inline_w);
        return Some(anchor.child(bar.pin(None, Some(0.0), Some(0.0), None)));
    }
    let [x, y] = *desk.connection.origins.get(id)?;
    let [stage_x, stage_y] = desk.connection.pane_stage_origin;
    let width = EXTENTS.find_w.min(w - s.s2);
    let top = y - stage_y + s.s1;
    // Held to the pane's trailing edge, the bar grows leftward with its
    // query: an anchor as wide as the pane, with no height to take a press.
    let anchor = el()
        .key("find-anchor")
        .absolute(x - stage_x, top)
        .w(w - s.s1);
    let bar = find_panel(desk, id, width, t)?.pin(None, Some(0.0), Some(0.0), None);
    Some(anchor.child(bar))
}

/// The widest the find bar grows to with a long query in a pane `pane_w`
/// wide: two fifths of it, and never narrower than its usual `width`.
fn find_reach(width: f32, pane_w: f32, t: &Tokens) -> f32 {
    (pane_w * 2.0 / 5.0).min(pane_w - t.space.s2).max(width)
}

/// A field, match count, case toggle and traversal buttons. A query that
/// matches nothing is the field's invalid state. Phones dock their own.
fn find_panel(desk: &Desk, id: &ResourceId, width: f32, t: &Tokens) -> Option<El> {
    let s = &t.space;
    let r = &t.roles;
    let find =
        (desk.connection.find.as_ref()).filter(|f| &f.terminal == id && desk.phone.is_none())?;
    let query = &desk.connection.find_query.text;
    let miss = find.index.is_none() && !query.is_empty();
    let case = find_case::view(find.case_sensitive, t);
    let status = find.status(query);
    let (font, ink) = if miss {
        (t.ty.caption, r.status.failed)
    } else {
        (t.ty.readout, r.text.dim)
    };
    // What the query and its count ask for: the bar hugs it (below).
    let measure = |words: &str, font| rune::text::measure(words, &[], font, None).0;
    // An empty or short query still gets a field worth typing into.
    let field_w = (measure(query, t.ty.body) + s.s2 + s.s2 + s.s1).max(s.s16 + s.s16);
    let status_w = if status.is_empty() {
        0.0
    } else {
        measure(&status, font) + s.s1
    };
    // Let the status shrink before the editor, even when a split is narrow.
    let search = row()
        .w(field_w + status_w)
        .min_w(0.0)
        .gap(s.s1)
        .items_center()
        .child(find_input(desk, miss, field_w, t))
        .children((!status.is_empty()).then(|| {
            text(status)
                .key("find-status")
                .role("status")
                .font(font)
                .color(ink.paint())
                .shrink()
                .min_w(0.0)
                .truncate()
        }));
    let tools = find_tools(case, !query.is_empty(), t);
    let body = if width < EXTENTS.find_inline_w {
        col()
            .py(s.s1)
            .gap(s.s1)
            .child(super::motion::typed(search.w_full()))
            .child(tools.w_full().justify_end())
    } else {
        row()
            .min_h(s.row_h + s.s2)
            .gap(s.s1)
            .items_center()
            .justify_between()
            .child(super::motion::typed(search.shrink()))
            .child(tools)
    };
    // A roomy bar hugs its query from its usual width up to its reach;
    // past that the field scrolls (`find_input`).
    let bar = if width < EXTENTS.find_inline_w {
        body.w(width)
    } else {
        let pane_w = desk.pane_area(id).map_or(width, |[w, _]| w);
        body.min_w(width).max_w(find_reach(width, pane_w, t))
    };
    let bar = bar
        .key("find-bar")
        .on_drag(keep_from_pane)
        // Keyboard help makes the toolbar's buttons a natural stop. Escape
        // belongs to Find there too, never to the terminal underneath it.
        .on_key(|d: &mut Desk, event, tx| {
            if event.key != rune::Key::Escape {
                return false;
            }
            d.find_key(event, tx)
        })
        .px(s.s1)
        .transition(pop(t));
    Some(
        Surface::new(Tier::Floating)
            .radius(t.radius.md)
            .ground(Ground::Glass(Glass::Floating, r.layer.overlay))
            .edge(Edging::Sheen)
            .dress(bar, t),
    )
}

fn find_tools(case: El, has_query: bool, t: &Tokens) -> El {
    let step = |icon, name, key, by| {
        IconButton::new(icon)
            .variant(IconButtonVariant::Ghost)
            .label(name)
            .disabled(!has_query)
            .on_press(move |d: &mut Desk| d.step_find(by))
            .build(&t.kit)
            .key(key)
            .help(name)
            .hit()
            .preserve_focus_on_press(!has_query)
    };
    row()
        .gap(t.space.s1)
        .items_center()
        .child(case)
        .child(step(&icons::ARROW_UP, "Older match", "find-older", -1))
        .child(step(&icons::ARROW_DOWN, "Newer match", "find-newer", 1))
        .child(close_button(
            "find-close",
            "Close find",
            CloseAt::Card,
            t,
            Desk::close_find,
        ))
}

/// The same editor and search callbacks in the desktop toolbar and phone dock.
pub(super) fn find_editor(desk: &Desk, miss: bool, font: TextStyle, t: &Tokens) -> El {
    let r = &t.roles;
    text_input(&desk.connection.find_query, font)
        .key("find-query")
        .label("Find in terminal")
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .color(r.text.text.paint())
        .placeholder("Find", r.text.faint.paint())
        .invalid(miss)
        .on_edit(|d: &mut Desk| &mut d.connection.find_query)
        .on_input_key(|d: &mut Desk, event, tx| d.find_key(event, tx))
        .on_input_change(|d: &mut Desk, _| d.run_search())
}

/// The find field: as wide as its query asks (`basis`), giving way when
/// the bar reaches its widest, where the query scrolls under a short fade
/// at the leading edge rather than cutting a glyph in half.
fn find_input(desk: &Desk, miss: bool, basis: f32, t: &Tokens) -> El {
    let s = &t.space;
    let r = &t.roles;
    let editor = find_editor(desk, miss, t.ty.body, t)
        .px(s.s2)
        .py(s.s1)
        .clip_fade(s.s2, 0.0, 0.0, 0.0);
    let editor = if desk.connection.find_query.text.is_empty() {
        editor
    } else {
        editor.described_by("find-status")
    };
    let field = row()
        .key("find-field")
        .w(basis)
        .min_w(s.s16)
        .grow(1.0)
        .items_center()
        .radius(t.radius.sm)
        .fill(r.layer.ground.paint())
        .focus_visible_within_ring(s.hairline, -s.hairline, r.border.focus.paint())
        .child(editor);
    if t.increased_contrast {
        field.border(s.hairline, r.border.control.paint())
    } else {
        field
    }
}

mod history;
pub(super) use history::history;

#[cfg(test)]
mod tests;
