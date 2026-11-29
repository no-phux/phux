//! Phone notices stay inside the terminal stage, never behind the composer.
use phux_design::State;
use rune::{Edge, El, ScrollSpec, Transition, col, el, row, text};
use rune_kit::toast_stack::ToastEntry;
use rune_kit::{IconButton, IconButtonVariant, ToastRegion};

use super::{EXTENTS, named_machine, notice_text, toast_hover};
use crate::desk::{Desk, Notice, NoticeKind};
use crate::host_color::dot;
use crate::ui::tokens::{Paint, Tier, Tokens};
use crate::ui::{badge, icons, pressable};

pub(super) fn view(desk: &Desk, entry: &ToastEntry<Notice>, t: &Tokens) -> El {
    let s = &t.space;
    // One readable notice at a time on a phone, even while a touch pauses
    // its timer. Dismiss/offer still advances the same unmodified queue.
    let stack = col()
        .key("toast-stack")
        .w_full()
        .shrink()
        .min_h(0.0)
        .items_center()
        .child(
            col()
                .key(format!("toast-entry-{}", entry.id))
                .w_full()
                .shrink()
                .min_h(0.0)
                .items_center()
                .child(card(desk, entry, t)),
        );
    // Both vertical pins provide the bound through the shrinking columns.
    // This empty region has no handlers: the terminal below a short toast
    // keeps its gestures.
    ToastRegion::new().toast(stack).build(&t.kit).pin(
        Some(s.s3),
        Some(s.s3),
        Some(s.s3),
        Some(s.s3),
    )
}

fn card(desk: &Desk, entry: &ToastEntry<Notice>, t: &Tokens) -> El {
    let s = &t.space;
    let notice = &entry.options;
    let id = entry.id;
    let ground = t.roles.layer.overlay.paint();
    let edge = match notice.kind {
        NoticeKind::Error => t.roles.status.failed_edge,
        NoticeKind::Info | NoticeKind::Tip => t.roles.border.base,
    };
    let close = IconButton::new(&icons::CLOSE)
        .variant(IconButtonVariant::Neutral)
        .label("Dismiss")
        .on_press(move |d: &mut Desk| d.dismiss_toast(id))
        .build(&t.kit)
        .key("toast-close")
        .size(s.touch_min, s.touch_min)
        .help("Dismiss");
    let body = row()
        .w_full()
        .items_start()
        .gap(s.s2)
        .children(
            named_machine(desk, &notice.text)
                .map(|host| dot(host, s.s2, ground).key("toast-machine").mt(s.s2)),
        )
        .children((notice.kind == NoticeKind::Error).then(|| {
            badge::mark(t, State::Failed, t.icon.size.sm)
                .key("toast-error")
                .mt(s.s3)
                .a11y_hidden()
        }))
        .child(notice_text(notice, t).grow(1.0).min_w(0.0).wrap_anywhere())
        .child(close);
    // Scroll the whole reading surface: at AX5 an offer can itself be
    // several lines tall. No fixed footer may squeeze its text or leave
    // only a fragment of the action above the composer.
    let contents = col()
        .key("toast-words")
        .w_full()
        .min_h(0.0)
        .shrink()
        .padding(s.s2)
        .gap(s.s2)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .scroll_edge_fade(s.s1)
        .scroll_margin(s.s2)
        .preserve_focus_on_press(true)
        .on_background_press(|_: &mut Desk| {})
        .on_hover_change(toast_hover)
        .child(body);
    let contents = match notice.action {
        Some((label, _)) => contents.child(
            pressable("toast-offer", t)
                .role("button")
                .label(label)
                .focusable(true)
                .w_full()
                .min_h(s.touch_min)
                .px(s.s2)
                .py(s.s1)
                .radius(t.radius.sm)
                .fill(t.roles.layer.raised.paint())
                .on_press(move |d: &mut Desk| d.take_offer_of(id))
                .child(
                    text(label)
                        .font(t.ty.caption)
                        .color(t.roles.text.text.paint())
                        .w_full()
                        .min_w(0.0)
                        .wrap(),
                ),
        )
        // Scroll padding alone does not provide content past the last
        // action. Keep its outward keyboard ring inside the viewport.
        .child(el().h(s.s2)),
        None => contents,
    };
    let card = col()
        .key("toast")
        .w_full()
        .max_w(EXTENTS.toast_w)
        .min_h(0.0)
        .shrink()
        .radius(t.radius.md)
        .continuous_corners()
        .fill(ground)
        .border(s.hairline, edge.paint())
        .transition(Transition::asymmetric(
            Transition::move_edge(Edge::Top).springs(t.motion.pop),
            Transition::opacity(),
        ))
        .child(contents);
    t.elevate(card, Tier::Floating)
}
