//! Folders dropped on the window from Finder (or any file manager): on
//! the title bar or the tab row, a new tab at the folder, with one tab as
//! with many; on the sidebar's sessions, a new session there, as Terminal
//! and iTerm2 open a dropped folder. A drop on a pane still pastes the
//! path (`Desk::drop_files`).

use rune::El;

use super::At;
use crate::desk::Desk;
use crate::ui::tokens::Tokens;

/// `e` taking folders dragged over it to open `at` them, outlined in the
/// focus ring's colour while a drop would land there. A drag with no
/// folder in it, or over a window showing another machine, passes by.
pub(crate) fn target(e: El, desk: &Desk, at: At, t: &Tokens) -> El {
    let hovered = desk.features.opened.hover == Some(at);
    let e = crate::ui::rows::drop_outline(e, hovered, t);
    e.on_drop_files(move |d: &mut Desk, paths, _| d.open_dropped(at, paths))
        .accepts_drag(|d: &Desk, paths| d.takes_dropped(paths))
        .on_drop_hover(move |d: &mut Desk, over, _| {
            let hover = &mut d.features.opened.hover;
            if over {
                *hover = Some(at);
            } else if *hover == Some(at) {
                *hover = None;
            }
        })
}

#[cfg(test)]
mod tests;
