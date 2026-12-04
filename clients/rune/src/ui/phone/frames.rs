//! The frames the phone's modals stand in. A modal leaves only its own
//! subtree live, so each stands in a frame over the whole phone whose last
//! child, in the top one, is the dock its fields are typed with
//! ([`super::view`]).

use rune::{Cx, El, col, el};

use super::{motion, notices, page_look, top_bar_slot};
use crate::desk::Desk;
use crate::desk::surfaces::Surface;
use crate::ui::tokens::Tokens;
use crate::ui::{Cover, settings, spatial};

/// Where a phone modal paints: over the content, the dock and every frame
/// under it.
pub(in crate::ui) const FRONT: i16 = 2;

/// A phone modal's frame: the whole phone, so the modal it carries can own
/// the dock that [`super::view`] ends the top one with. `region` is the room above
/// the dock, the content box it covered before, holding everything the
/// modal shows; what it pins and covers lands there as it did. The region
/// enters with no effect of its own, so what it holds plays its entrance.
pub(in crate::ui) fn frame(key: impl Into<String>, region: El) -> El {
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
/// owns the dock its keys come from. The picker covers the stage under the
/// top bar's slot, down to the dock; tabs and a find bar under the stage
/// are as inert as the stage while it shows, so it covers them too.
fn picker_frame(desk: &Desk, top: f32) -> Option<El> {
    let panel = spatial::picker_panel(desk, &page_look(desk))?;
    let room = el()
        .pin(Some(0.0), Some(top + top_bar_slot()), Some(0.0), Some(0.0))
        .transition(rune::Transition::none())
        .child(panel);
    Some(
        frame("phone-picker-modal", el().child(room))
            .modal(true, Desk::close_phone_picker)
            .on_key(|d: &mut Desk, event, _| d.phone_picker_key(event))
            .on_paste(|_: &mut Desk, _, _| {}),
    )
}

/// The frame of a modal whose scrim, `room`, fades in and out: the frame
/// arrives as nothing, leaving the fade to the scrim, and goes as it does.
pub(in crate::ui) fn scrim_frame(key: &str, room: El, label: &str) -> El {
    frame(key, el().child(room))
        .label(label.to_owned())
        .transition(motion::holding(rune::Transition::opacity()))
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
/// stand: what stays in the content box (the frost, a drawer a finger is
/// still pulling, the kit's context menu), and the frames of its modals
/// over the whole phone, back to front ([`frame`]). Each modal
/// builds its own frame on a phone; one that does not (the galaxy) is
/// framed here, so it still stands in order among them. The pane picker
/// and Settings, modals over the stage, come first, as the stage does.
pub(super) fn surfaces(desk: &Desk, p: &Tokens, top: f32, cx: &Cx<Desk>) -> (Vec<El>, Vec<El>) {
    let mut content = Vec::new();
    let mut frames: Vec<El> = picker_frame(desk, top)
        .into_iter()
        .chain(settings_frame(desk, top))
        .collect();
    for surface in desk.surfaces() {
        if matches!(surface, Surface::PhoneNavigation | Surface::PhonePull) {
            content.extend(super::navigation::frost(desk));
        }
        let Some(view) = crate::ui::surface_view(surface, desk, p, top, cx) else {
            continue;
        };
        match surface {
            Surface::PhonePull | Surface::ContextMenu | Surface::Toasts => content.push(view),
            Surface::Galaxy => frames.push(frame("galaxy-frame", el().child(view))),
            _ => frames.push(view),
        }
    }
    (content, frames)
}
