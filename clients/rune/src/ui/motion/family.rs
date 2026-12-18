//! One entrance and exit per family of floating surface, the motion twin
//! of the surface presets (`controls::Surface::menu`, `dialog`, `bar`,
//! `drawer`, `bottom_sheet`, `page`): every member of a family comes and
//! goes the same way, whichever view builds it. Each is made only of the
//! tokens' springs through [`gate`], so Reduce Motion and `motion = "off"`
//! land every one in the frame it starts.
//!
//! - A menu shows whole in the frame its key or press lands and is gone in
//!   the frame it is sent away, as the menus it stands for open ([`menu`]).
//! - A dialog scales up from the enter scale on the pop springs, solid a
//!   few frames in; its scrim fades on the same springs, solid as soon, so
//!   the two arrive and leave as one ([`dialog`], [`dialog_scrim`]).
//! - A bar fades in and out where it stands, as a dialog's scrim does
//!   ([`bar`]).
//! - A drawer slides in from the trailing edge fading up on the drawer
//!   springs; its dim fades on the same springs ([`drawer`], [`dim`]).
//! - A bottom sheet rises whole from the bottom edge on the drawer springs
//!   and lowers the same way; its dim fades with it, and what holds it
//!   leaves as it does ([`bottom_sheet`], [`dim`], [`sheet_holder`]).
//! - A page rises and lowers as a bottom sheet does ([`page`]).

use rune::{Edge, El, Transition};

use super::{fade_on, gate, modal, slide_fade};
use crate::ui::phone::motion::{holding, sheet};
use crate::ui::tokens::Tokens;

/// A menu: whole in the frame it is summoned and gone in the frame it is
/// sent away, nothing in it fading or growing in: the palette, the phone's
/// long-press menu and its pane picker.
pub(crate) fn menu(e: El) -> El {
    e.instant_entrances().transition(Transition::none())
}

/// A dialog's panel: it scales up from the enter scale on the pop springs
/// and fades out on their exit, solid early both ways
/// ([`solid_soon`](super::solid_soon)), so the terminal under it never
/// reads through its words. A sheet, the confirm card, the popup.
pub(crate) fn dialog(t: &Tokens) -> Transition {
    gate(t, t.enter())
}

/// What holds a dialog: its scrim, or the holder of its scrim and card. It
/// fades on the pop springs, solid as soon as the panel it carries, so the
/// two arrive and leave as one ([`modal`]).
pub(crate) fn dialog_scrim(t: &Tokens) -> Transition {
    modal(t)
}

/// A bar floating over the terminal fades in and out where it stands, on
/// the pop springs and solid early, as a dialog's scrim does: find,
/// which-key, the way back to live, a question's bar. It never scales, so
/// a bar's buttons keep their whole touch size from the frame they show.
pub(crate) fn bar(t: &Tokens) -> Transition {
    modal(t)
}

/// A drawer slides in from the window's trailing edge fading up on the
/// drawer springs, and back out to it: the Inbox.
pub(crate) fn drawer(t: &Tokens) -> Transition {
    slide_fade(Edge::Trailing, t.motion.drawer, t)
}

/// The dim behind a drawer or a sheet: it fades on the drawer springs the
/// panel in front of it moves on, so the two arrive and leave together.
pub(crate) fn dim(t: &Tokens) -> Transition {
    fade_on(t.motion.drawer, t)
}

/// A phone sheet on the bottom edge rises whole by its height on the
/// drawer springs and lowers the same way (`phone::motion::sheet`).
pub(crate) fn bottom_sheet(t: &Tokens) -> Transition {
    gate(t, sheet(t))
}

/// What holds a sheet or a page: it arrives as nothing, leaving the rise
/// to the panel inside, and leaves lowering as the panel does, taking it.
pub(crate) fn sheet_holder(t: &Tokens) -> Transition {
    gate(t, holding(sheet(t)))
}

/// A phone page that fills the screen rises and lowers as a bottom sheet
/// does: the phone's palette, its Inbox.
pub(crate) fn page(t: &Tokens) -> Transition {
    bottom_sheet(t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::tokens::Inputs;
    use rune::SpringPair;

    fn tokens(reduce_motion: bool) -> std::rc::Rc<Tokens> {
        Tokens::resolve(&Inputs {
            reduce_motion,
            ..Inputs::system(true)
        })
    }

    /// Every family's transitions, by name.
    fn all(t: &Tokens) -> Vec<(&'static str, Transition)> {
        vec![
            ("dialog", dialog(t)),
            ("dialog_scrim", dialog_scrim(t)),
            ("bar", bar(t)),
            ("drawer", drawer(t)),
            ("dim", dim(t)),
            ("bottom_sheet", bottom_sheet(t)),
            ("sheet_holder", sheet_holder(t)),
            ("page", page(t)),
        ]
    }

    #[test]
    fn every_family_lands_at_once_under_reduce_motion_and_springs_without() {
        for (name, transition) in all(&tokens(true)) {
            assert_eq!(transition.springs, SpringPair::NONE, "{name}");
        }
        for (name, transition) in all(&tokens(false)) {
            assert_ne!(transition.springs, SpringPair::NONE, "{name}");
        }
    }

    /// A dialog and its scrim move on one pair of springs, as a drawer or
    /// a sheet and its dim do, so each pair arrives and leaves as one.
    #[test]
    fn a_panel_and_what_dims_behind_it_share_their_springs() {
        let t = tokens(false);
        assert_eq!(dialog(&t).springs, dialog_scrim(&t).springs);
        assert_eq!(drawer(&t).springs, dim(&t).springs);
        assert_eq!(bottom_sheet(&t).springs, dim(&t).springs);
        assert_eq!(bottom_sheet(&t).springs, sheet_holder(&t).springs);
    }
}
