//! What goes over panes that have stopped updating, or over a picture held
//! from the last connection: what happened, and a way to act.

use rune::{El, col, row, text};

use super::super::controls::Surface;
use super::super::tokens::Tier;
use super::super::{Paint, keep_from_pane};
use super::{Act, Tokens, Voice, mid_sentence, said, updates_can_fix};
use crate::desk::Desk;
use crate::desk::link::Banner;
use crate::ui::tokens::layout::STATUS;
/// Over panes that have stopped updating: what happened, and a way to act.
/// It floats, so it never resizes a terminal. On the raised tier, opaque.
pub(in crate::ui) fn banner(desk: &Desk, p: &Tokens) -> Option<El> {
    let t = p;
    let stage = &desk.link.stage;
    // A banner that went fades out as it was, its buttons dead.
    let (banner, fade, leaving) = match (desk.banner(), &stage.banner_leaving) {
        (Some(banner), _) => (banner, &stage.banner_fade, false),
        (None, Some((_, banner, fade))) => (banner.clone(), fade, true),
        (None, None) => return None,
    };
    let machine = desk.machines.label();
    let remote = desk.machines.current.is_some();
    let (lost, why) = match &banner {
        // Short, so a narrow window still shows the state.
        // A phone that knows why names it, and still says it's on it.
        Banner::Reconnecting(why) => desk.quiet_title().map_or_else(
            || {
                let lost = format!("Reconnecting to {}…", mid_sentence(machine));
                (lost, why.clone())
            },
            |title| (title, format!("Reconnecting… {why}")),
        ),
        Banner::Switching => (
            format!("Switching to {}…", mid_sentence(machine)),
            "This window moves there as soon as it answers.".to_owned(),
        ),
        Banner::Stuck(standing) => said(desk, standing),
    };
    // The phone app has no updater to check with.
    let update = desk.native.is_none()
        && matches!(&banner, Banner::Stuck(standing) if updates_can_fix(standing, remote));
    let repair = match &banner {
        Banner::Stuck(standing) => super::phone::repair(desk, standing, "banner-pair"),
        _ => None,
    };
    let actions: Vec<Act> = update
        .then(|| {
            Act::new("Check for updates", "banner-update", |d| {
                d.updater.check_now();
            })
        })
        .into_iter()
        .chain(repair)
        .chain([if banner == Banner::Switching {
            Act::new("Other hosts…", "banner-machines", Desk::toggle_machines).secondary()
        } else {
            Act::new("Retry", "banner-retry", Desk::reconnect)
        }])
        .collect();
    let banner = if desk.phone.is_some() {
        super::phone::banner(desk, lost, why, &actions, p)
    } else {
        desktop_banner(desk, lost, why, update, &actions, t)
    };
    let banner = if leaving {
        banner.inert().a11y_hidden()
    } else {
        banner
    };
    Some(super::super::motion::connection_notice(banner, fade, t))
}

/// The desktop's banner: the machine's dot, what happened and why, the
/// buttons. Under the title bar, or at the foot of the window when the
/// focused terminal's cursor is in its top third, so it never covers it.
fn desktop_banner(
    desk: &Desk,
    lost: String,
    why: String,
    update: bool,
    actions: &[Act],
    t: &Tokens,
) -> El {
    let s = &t.space;
    let machine = desk.machines.label();
    let fill = t.roles.layer.overlay.paint();
    let surface = row()
        .key("reconnect-banner")
        .on_drag(keep_from_pane)
        .w_full()
        .max_w(if update {
            STATUS.update_banner_w
        } else {
            STATUS.banner_w
        })
        .px(s.card_inset)
        .py(s.s2)
        .gap(s.s3)
        .radius(t.radius.md)
        .continuous_corners()
        .items_center()
        .fill(fill)
        .child(crate::host_color::dot(machine, s.s2, fill))
        .child(
            col()
                .gap(s.s0_5)
                .grow(1.0)
                .min_w(0.0)
                .child(
                    text(lost)
                        .font(t.ty.label.semibold())
                        .color(t.roles.text.text.paint())
                        .truncate(),
                )
                .child(
                    text(why)
                        .font(t.ty.caption)
                        .color(t.roles.text.dim.paint())
                        .wrap(),
                ),
        )
        .children(Act::prioritized(actions).map(|act| act.button(t)));
    let place = col().key("reconnect-feedback");
    // Where it came, it stays: a banner never jumps as the link changes.
    let top = super::phone::banner_top(desk);
    let top = desk.link.stage.banner_low.map_or(top, |low| low.max(top));
    let place = place.absolute(0.0, top).w_full();
    place
        .px(s.s3)
        .items_center()
        .child(Surface::new(Tier::Raised).dress(surface, t))
}
