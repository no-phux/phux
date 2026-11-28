//! What floats over the terminals: the find bar, a held-⌘ link's underline,
//! a toast, and, while history is scrolled back, a position rail and a way
//! back to live. Also the overlays' shared pieces: their extents, glass,
//! icon buttons and key hints.

pub(super) use super::tokens::layout::OVERLAY as EXTENTS;
use phux_client_runtime::publication::GridFrame;
use phux_design::{Rgba8, State};
use phux_protocol::ids::ResourceId;
use rune::{Edge, El, Transition, col, el, row, text, text_input};
use rune_kit::toast_stack::{ToastEntry, VISIBLE};
use rune_kit::{Button, ButtonVariant, ControlSize, SegmentedControl, ToastRegion};

use super::tokens::{Paint, Tier, Tokens, Voice};
use super::{badge, icon_press, icons, keep_from_pane, terminal_padding};
use crate::desk::notice::ToastInput;
use crate::desk::{Desk, Notice, NoticeKind};
use crate::grid::Metrics;
use crate::host_color::{dot, named};

pub(super) use super::tokens::GlassSurface as Glass;

/// `panel` on `layer`, or glass over the terminal when the look puts glass
/// on this surface and the window lets it draw: the layer as a tint at the
/// `Settings.glass` alpha, never thinner than the verified floor.
/// Opaque under increased contrast, reduce transparency and forced
/// colours, and on a phone, whose one blur is its dock.
pub(super) fn glass(panel: El, t: &Tokens, layer: Rgba8, surface: Glass, phone: bool) -> El {
    if phone {
        return panel.fill(layer.paint());
    }
    t.glass_panel(panel, surface, layer, layer)
}

/// Exits fade; entries scale up from `enter_scale` on the pop spring.
pub(super) fn pop(t: &Tokens) -> Transition {
    t.enter()
}

/// The held-⌘ link's underline, in grid points: a hairline of the accent's
/// text ink.
pub fn link_underline(desk: &Desk, id: &ResourceId, m: &Metrics, p: &Tokens) -> Vec<El> {
    let t = p;
    let Some((_, link)) = desk.pointer.hover.as_ref().filter(|(t, _)| t == id) else {
        return Vec::new();
    };
    let thick = t.space.hairline;
    let ink = t.roles.accent.accent_text.paint();
    link.spans
        .iter()
        .map(|&(row, start, end)| {
            el().absolute(
                f32::from(start) * m.cell_w,
                f32::from(row + 1) * m.cell_h - thick,
            )
            .w(f32::from(end.saturating_sub(start)) * m.cell_w)
            .h(thick)
            .fill(ink)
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
    row()
        .gap(t.space.s1)
        .items_center()
        .child(shortcut_text(key, t))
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
    let r = &t.roles;
    let (role, ink) = match notice.kind {
        NoticeKind::Info | NoticeKind::Tip => ("status", r.text.dim),
        NoticeKind::Error => ("alert", r.text.text),
    };
    let words = text(notice.text.clone())
        .role(role)
        .font(t.ty.caption)
        .color(ink.paint())
        .wrap()
        .grow(1.0)
        .min_w(0.0);
    match notice.kind {
        NoticeKind::Error => row()
            .gap(t.space.icon_gap)
            .items_center()
            .grow(1.0)
            .min_w(0.0)
            .child(badge::mark(t, State::Failed, t.icon.size.sm).a11y_hidden())
            .child(words),
        NoticeKind::Info | NoticeKind::Tip => words,
    }
}

/// The toasts, bottom left (top on a phone), clear of the live pill, in
/// the kit's notifications region: the front one alone while the stack is
/// collapsed, and up to [`VISIBLE`] of them, newest nearest the edge,
/// while the pointer holds it open (`Desk::toasts`). Timers pause while
/// it is open. The inbox's footer says the front one instead while the
/// drawer is open. Opaque: the house look keeps glass off toasts
/// (`material.glass.where`).
pub fn toast(desk: &Desk, p: &Tokens) -> Option<El> {
    let t = p;
    if desk.inbox.open {
        return None;
    }
    let toasts = desk.toasts();
    let front = toasts.front()?;
    let s = &t.space;
    let phone = desk.phone.is_some();
    let shown: Vec<_> = if toasts.expanded() {
        toasts.entries().iter().rev().take(VISIBLE).collect()
    } else {
        vec![front]
    };
    // Newest nearest the window's edge: the foot on a desktop, the top on
    // a phone.
    let lines = shown.into_iter().map(|entry| {
        let line = row()
            .w_full()
            .child(toast_card(desk, entry, entry.id == front.id, t));
        if phone { line.center() } else { line }
    });
    let lines: Vec<_> = if phone {
        lines.collect()
    } else {
        let mut v: Vec<_> = lines.collect();
        v.reverse();
        v
    };
    let stack = col()
        .key("toast-stack")
        .w_full()
        .gap(s.s2)
        .on_hover_change(|d: &mut Desk, inside: bool, tx: &mut rune::Tx| {
            let input = if inside {
                ToastInput::PointerOver
            } else {
                ToastInput::PointerLeft
            };
            d.toast_input(input, tx);
        })
        .children(lines);
    // A phone's prompt sits on the stage's last row, so a notice there goes
    // to the top instead, centred, where it is a passing word, not a place
    // to act.
    let (top, bottom) = if phone {
        (Some(s.s3), None)
    } else {
        (None, Some(s.s3))
    };
    let region =
        ToastRegion::new()
            .toast(stack)
            .build(&t.kit)
            .pin(Some(s.s3), top, Some(s.s3), bottom);
    Some(region)
}

/// One toast: its words (with the machine's dot when it names one), its
/// offer and its close. The front toast keeps the plain keys
/// (`toast`, `toast-offer`, `toast-close`); those behind it add their id.
fn toast_card(desk: &Desk, entry: &ToastEntry<Notice>, front: bool, t: &Tokens) -> El {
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
    let phone = desk.phone.is_some();
    let ground = t.roles.layer.overlay.paint();
    let toast = row()
        .key(key("toast"))
        .on_drag(keep_from_pane)
        .shrink()
        .max_w(EXTENTS.toast_w)
        .min_h(s.row_h + s.s2)
        .pl(s.s3)
        .pr(s.s1)
        .py(s.s1)
        .gap(s.s2)
        .items_center()
        .radius(t.radius.md)
        .continuous_corners()
        .fill(ground)
        .transition(Transition::asymmetric(
            Transition::move_edge(if phone { Edge::Top } else { Edge::Bottom })
                .springs(t.motion.pop),
            Transition::opacity(),
        ))
        .children(named_machine(desk, &notice.text).map(|host| dot(host, s.s2, ground)))
        .child(notice_words(notice, t));
    let toast = t.elevate_framed(toast, Tier::Floating, t.radius.md);
    let target = |button: El| {
        if phone {
            button.min_w(s.touch_min).min_h(s.touch_min)
        } else {
            button
        }
    };
    let toast = match notice.action {
        Some((label, _)) => toast.child(target(
            Button::new(label)
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press(move |d: &mut Desk| d.take_offer_of(id))
                .build(&t.kit)
                .key(key("toast-offer")),
        )),
        None => toast,
    };
    toast.child(target(
        rune_kit::IconButton::new(&icons::CLOSE)
            .variant(rune_kit::IconButtonVariant::Ghost)
            .control_size(ControlSize::Small)
            .label("Dismiss")
            .on_press(move |d: &mut Desk| d.dismiss_toast(id))
            .build(&t.kit)
            .key(key("toast-close"))
            .help("Dismiss"),
    ))
}

/// The find bar, top right of the pane find belongs to: a field, the
/// match count, case and the steps. A query that matches nothing is the
/// field's invalid state. A phone docks its own above the key bar.
pub fn find_bar(desk: &Desk, id: &ResourceId, area: [f32; 2], t: &Tokens) -> Option<El> {
    if find_needs_stage(area, t) {
        return None;
    }
    let s = &t.space;
    let width = EXTENTS.find_w.min(area[0] - s.s2);
    let pad = terminal_padding(desk);
    let left = pad + area[0] - width - s.s1;
    Some(find_panel(desk, id, width, t)?.absolute(left, pad + s.s1))
}

fn find_needs_stage([w, h]: [f32; 2], t: &Tokens) -> bool {
    w < EXTENTS.find_min_w + t.space.s2 || h < t.space.s16
}

/// Keep the editor and controls reachable when a split is too small to
/// contain even the stacked layout. The search still belongs to its pane.
pub(super) fn stage_find(desk: &Desk, t: &Tokens) -> Option<El> {
    let id = &desk.connection.find.as_ref()?.terminal;
    if !find_needs_stage(desk.pane_area(id)?, t) {
        return None;
    }
    let inset = t.space.s2;
    Some(
        find_panel(desk, id, EXTENTS.find_inline_w, t)?
            .pin(None, Some(inset), Some(inset), None)
            .paint_order(1),
    )
}

fn find_panel(desk: &Desk, id: &ResourceId, width: f32, t: &Tokens) -> Option<El> {
    let s = &t.space;
    let r = &t.roles;
    let find =
        (desk.connection.find.as_ref()).filter(|f| &f.terminal == id && desk.phone.is_none())?;
    let query = &desk.connection.find_query.text;
    let miss = find.index.is_none() && !query.is_empty();
    let case = SegmentedControl::new(&["Aa"], find.case_sensitive.then_some(0))
        .label("Match case")
        .fit()
        .on_pick(|d: &mut Desk, _, _| d.toggle_find_case())
        .build(&t.kit)
        .key("find-case");
    let status = find.status(query);
    let (font, ink) = if miss {
        (t.ty.caption, r.status.failed)
    } else {
        (t.ty.readout, r.text.dim)
    };
    // Let the status shrink before the editor, even when a split is narrow.
    let search = row()
        .min_w(0.0)
        .gap(s.s1)
        .items_center()
        .child(find_input(desk, miss, t).min_w(s.s16))
        .children((!status.is_empty()).then(|| {
            text(status)
                .font(font)
                .color(ink.paint())
                .shrink()
                .min_w(0.0)
                .truncate()
        }));
    let tools = find_tools(case, t);
    let body = if width < EXTENTS.find_inline_w {
        col()
            .py(s.s1)
            .gap(s.s1)
            .child(search.w_full())
            .child(tools.w_full().justify_end())
    } else {
        row()
            .min_h(s.row_h + s.s2)
            .gap(s.s1)
            .items_center()
            .child(search.grow(1.0))
            .child(tools)
    };
    let bar = body
        .key("find-bar")
        .w(width)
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
        .radius(t.radius.md)
        .transition(pop(t));
    let bar = glass(bar, t, r.layer.overlay, Glass::Floating, false);
    Some(t.elevate_framed(bar, Tier::Floating, t.radius.md))
}

fn find_tools(case: El, t: &Tokens) -> El {
    row()
        .gap(t.space.s1)
        .items_center()
        .child(case)
        .child(
            icon_press(&icons::ARROW_UP, "Older match", "find-older", t, |d| {
                d.step_find(-1)
            })
            .help("Older match"),
        )
        .child(
            icon_press(&icons::ARROW_DOWN, "Newer match", "find-newer", t, |d| {
                d.step_find(1)
            })
            .help("Newer match"),
        )
        .child(
            icon_press(
                &icons::CLOSE,
                "Close find",
                "find-close",
                t,
                Desk::close_find,
            )
            .help("Close find"),
        )
}

fn find_input(desk: &Desk, miss: bool, t: &Tokens) -> El {
    let s = &t.space;
    let r = &t.roles;
    let field = text_input(&desk.connection.find_query, t.ty.body)
        .key("find-query")
        .label("Find in terminal")
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .px(s.s2)
        .py(s.s1)
        .radius(t.radius.sm)
        .fill(r.layer.ground.paint())
        .focus_visible_within_ring(s.hairline, -s.hairline, r.border.focus.paint())
        .color(r.text.text.paint())
        .placeholder("Find", r.text.faint.paint())
        .invalid(miss)
        .on_edit(|d: &mut Desk| &mut d.connection.find_query)
        .on_input_key(|d: &mut Desk, event, tx| d.find_key(event, tx))
        .on_input_change(|d: &mut Desk, _| d.run_search());
    if t.increased_contrast {
        field.border(s.hairline, r.border.control.paint())
    } else {
        field
    }
}

/// The pill's words: how much arrived while you were back in history.
fn live_words(unread: u64) -> String {
    match unread {
        0 => "Back to live".to_owned(),
        1 => "1 new line".to_owned(),
        n => format!("{n} new lines"),
    }
}

/// Where the viewport sits in history, and a pill back to the live tail,
/// only while scrolled back. The pill is a button: the primary fill while
/// lines wait, quiet otherwise.
pub fn history(
    desk: &Desk,
    id: &ResourceId,
    frame: &GridFrame,
    area: [f32; 2],
    p: &Tokens,
) -> Vec<El> {
    let t = p;
    let s = &t.space;
    let bar = frame.scrollbar;
    if bar.at_tail() || bar.total == 0 {
        return Vec::new();
    }
    let track = area[1];
    let thumb = (bar.len as f32 / bar.total as f32 * track).clamp(s.s6.min(track), track);
    // Not at the tail, so there is history above or below to travel.
    let travel = bar.total.saturating_sub(bar.len).max(1) as f32;
    let top = bar.offset as f32 / travel * (track - thumb);
    let rail_w = s.s1;
    let pad = terminal_padding(desk);
    // On the phone the rail sits just inside the grid's trailing edge.
    let rail_offset = if pad == 0.0 {
        -rail_w
    } else {
        (pad - rail_w) / 2.0
    };
    let rail = el()
        .key(format!("rail-{id}"))
        .absolute(
            pad + area[0] + rail_offset,
            pad + top.clamp(0.0, track - thumb),
        )
        .w(rail_w)
        .h(thumb)
        .radius(t.radius.full)
        .fill(t.roles.border.strong.paint())
        .inert();
    let unread = desk.unread_rows(id);
    let target = id.clone();
    let variant = if unread > 0 {
        ButtonVariant::Submit
    } else {
        ButtonVariant::GhostMuted
    };
    let pill = Button::new(live_words(unread))
        .variant(variant)
        .icon(&icons::ARROW_DOWN)
        .on_press(move |d: &mut Desk| d.follow_live(&target))
        .build(&t.kit)
        .key(format!("live-{id}"))
        .pin(None, None, Some(pad + s.s2), Some(pad + s.s2))
        .transition(pop(t));
    let pill = if unread == 0 {
        t.elevate_framed(
            pill.fill(t.roles.layer.overlay.paint()),
            Tier::Floating,
            t.kit.radius.md,
        )
    } else {
        t.elevate(pill, Tier::Floating)
    };
    let pill = if desk.phone.is_some() {
        pill.min_h(s.touch_min).min_w(s.touch_min)
    } else {
        pill
    };
    vec![rail, pill]
}

/// A column of words a surface shows in place of content.
pub(super) fn empty_note(words: impl Into<String>, t: &Tokens) -> El {
    col().w_full().py(t.space.s4).items_center().child(
        text(words.into())
            .font(t.ty.caption)
            .color(t.roles.text.dim.paint()),
    )
}

#[cfg(test)]
mod tests;
