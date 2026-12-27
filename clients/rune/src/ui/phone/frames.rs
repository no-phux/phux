//! The frames the phone's modals stand in. A modal leaves only its own
//! subtree live, so each stands in a frame over the whole phone whose last
//! child, in the top one, is the dock its fields are typed with
//! ([`super::view`]).

use rune::{Cx, El, col, el};

use super::{
    Look,
    bars::{pane_pills, tab_pills},
    motion, notices, page_look, top_bar_slot,
};
use crate::desk::Desk;
use crate::desk::surfaces::Surface;
use crate::ui::tokens::Tokens;
use crate::ui::{Cover, settings, spatial};

/// Where a phone modal paints: over the content, the dock and every frame
/// under it.
pub(in crate::ui) const FRONT: i16 = 2;

/// The tab dock sits outside the content frame, below its overlays. Hold
/// its room before the first pane so the canvas opens at its final size.
pub(super) fn tab_dock(desk: &Desk, p: &Look) -> Option<El> {
    if desk.settings_open {
        return None;
    }
    #[cfg(feature = "line2")]
    if desk.shows_two() {
        return super::two::tabs(desk, p);
    }
    let tabs = tab_pills(desk, p).or_else(|| {
        desk.connection
            .shown
            .is_none()
            .then(|| el().h(p.space.touch_min).inert())
    });
    // With one tab its row holds only New tab, which Terminal actions
    // keeps: a second + under the pane strip's would read as the same.
    let one_tab = desk.connection.tabs.list.len() < 2;
    let dock = match pane_pills(desk, p) {
        Some(panes) => Some(
            col()
                .w_full()
                .child(panes)
                .children(tabs.filter(|_| !one_tab)),
        ),
        None => tabs,
    };
    // Combine both reasons to dim this dock on its existing nodes. Adding
    // a holder would make that extra node pop out on the keyboard handoff.
    let (opacity, spring) = if desk.phone_sessions_open() {
        (0.0, p.motion.control.exit)
    } else {
        let opacity = if desk.offline() {
            crate::ui::tokens::OFFLINE_OPACITY
        } else {
            1.0
        };
        (opacity, p.motion.drawer.enter)
    };
    dock.map(|tabs| tabs.opacity(opacity).opacity_motion(spring))
}

/// A phone modal's frame: the whole phone, so the modal it carries can own
/// the dock that [`super::view`] ends the top one with. `region` is the room above
/// the dock, the content box it covered before, holding everything the
/// modal shows; what it pins and covers lands there as it did. The region
/// enters with no effect of its own, so what it holds plays its entrance.
pub(in crate::ui) fn frame(key: impl rune::IntoMemoKey, region: El) -> El {
    col().key(key).cover().paint_order(FRONT).child(
        region
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .min_w(0.0)
            .transition(rune::Transition::none()),
    )
}

/// The pane picker's frame: a modal of its own over the whole phone, so it
/// owns the dock its keys come from. The picker covers the spatial shell,
/// where it lies (the frame stands where the phone does), as it did as the
/// shell's own child.
fn picker_frame(desk: &Desk) -> Option<El> {
    let panel = spatial::picker_panel(desk, &page_look(desk))?;
    let [x, y, w, h] = desk.phone.as_ref()?.shell;
    let room = el()
        .absolute(x, y)
        .size(w, h)
        .transition(rune::Transition::none())
        .child(panel);
    // A menu: whole in the frame it opens and gone in the one it closes.
    Some(
        crate::ui::motion::family::menu(frame("phone-picker-modal", el().child(room)))
            .modal(true, Desk::close_phone_picker)
            .on_key(|d: &mut Desk, event, _| d.phone_picker_key(event))
            .on_paste(|_: &mut Desk, _, _| {}),
    )
}

/// The frame of a modal whose scrim, `room`, fades in and out: the frame
/// arrives as nothing, leaving the fade to the scrim, and goes as it does.
pub(in crate::ui) fn scrim_frame(key: &str, room: El, label: &str, t: &Tokens) -> El {
    frame(key, el().child(room))
        .label(label.to_owned())
        .transition(motion::holding(crate::ui::motion::family::dialog_scrim(t)))
}

/// Settings' frame: the page goes a level in over the stage and up over the
/// top bar's slot, as it did in the stage, with the confirm bar and the
/// notices over it, as they paint over the terminal. The stage's room
/// starts under the top inset and the bar's slot and ends on the dock:
/// Settings hides the tabs and find that would end it sooner.
fn settings_frame(desk: &Desk, top: f32) -> Option<El> {
    if !desk.settings_open {
        return None;
    }
    let p = page_look(desk);
    let room = el()
        .key("phone-settings-stage")
        .pin(Some(0.0), Some(top + top_bar_slot()), Some(0.0), Some(0.0))
        .transition(rune::Transition::none())
        .child(settings::view(desk, &p))
        .children(notices(desk, &p));
    Some(
        frame("settings-modal", el().child(room))
            .modal_tx(true, Desk::settings_escape)
            .label("Settings")
            // It arrives as nothing, leaving the entrance to the page; the
            // page goes as part of it, so it leaves as the page would.
            .transition(motion::holding(motion::level(true, &p))),
    )
}

/// The phone's floating surfaces in the same order, split by where they
/// stand: what stays in the content box (the frost, the kit's context
/// menu), and the frames of its modals over the whole phone (Sessions even
/// while a finger still pulls it in), back to front ([`frame`]). Each modal
/// builds its own frame on a phone; one that does not (the galaxy) is
/// framed here, so it still stands in order among them. The pane picker
/// and Settings, modals over the stage, come first, as the stage does.
pub(super) fn surfaces(desk: &Desk, p: &Tokens, top: f32, cx: &Cx<Desk>) -> (Vec<El>, Vec<El>) {
    let mut content = Vec::new();
    let mut frames: Vec<El> = picker_frame(desk)
        .into_iter()
        .chain(settings_frame(desk, top))
        .collect();
    // Sessions paints over a page leaving as it comes in; a modal opened
    // over it paints over it in turn, as Rune routes input to the modal
    // that paints in front.
    let mut over_sessions = false;
    for surface in desk.surfaces() {
        let navigation = matches!(surface, Surface::PhoneNavigation | Surface::PhonePull);
        if navigation {
            content.extend(super::navigation::frost(desk));
        }
        let Some(view) = crate::ui::surface_view(surface, desk, p, top, cx) else {
            continue;
        };
        let view = match surface {
            Surface::ContextMenu | Surface::Toasts => {
                content.push(view);
                continue;
            }
            Surface::Galaxy => frame("galaxy-frame", el().child(view)),
            _ => view,
        };
        frames.push(if over_sessions {
            view.paint_order(super::navigation::OVER)
        } else {
            view
        });
        over_sessions |= navigation;
    }
    (content, frames)
}
