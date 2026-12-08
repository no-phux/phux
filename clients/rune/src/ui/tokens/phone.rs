//! The phone form factor's tokens: its type roles and
//! page margin at the brand's iOS values, the iOS text size the bridge
//! reports, and the tokens for a terminal ground.
//!
//! The phone's sizes are the tokens' iOS values, which design-gen emits
//! beside the desktop ones (`IOS_TYPE_ROLE`, `IOS_SPACE`).

use std::cell::Cell;
use std::rc::Rc;

use phux_design::tokens as tok;
use rune::{Color, Cx};

use super::{Form, Inputs, Tokens, Type, forced, style};
use crate::desk::Desk;
use crate::desk::accessibility::ContentSize;
use crate::theme::Theme;

/// The seven roles at the phone's sizes, times `scale`; `mono` is `label`
/// in the chrome's mono face.
pub(crate) fn ty(scale: f32) -> Type {
    let r = &tok::IOS_TYPE_ROLE;
    let roles = [
        r.micro, r.caption, r.label, r.body, r.lead, r.title, r.display,
    ];
    Type::from_roles(roles.map(|r| style(&r, scale)))
}

/// A phone page's inset from the screen's edge.
pub(crate) const fn page_margin() -> f32 {
    tok::IOS_SPACE.page_margin
}

/// The system contrast and Reduce Motion the phone's view read on its
/// latest run, for the surfaces it hosts that have no `Cx` (and the host's
/// edge colour).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct System {
    increased_contrast: bool,
    forced: Option<forced::Forced>,
    reduce_motion: bool,
}

thread_local! {
    static SYSTEM: Cell<System> = Cell::new(System::default());
}

/// Note the system contrast and Reduce Motion for this run of the phone's
/// view; every
/// [`Tokens::for_phone`] after it takes it.
pub(crate) fn observe(cx: &Cx<Desk>) {
    SYSTEM.set(System {
        increased_contrast: cx.system_increased_contrast(),
        forced: cx.system_contrast().map(forced::Forced::from),
        reduce_motion: cx.is_reduced_motion(),
    });
}

/// Which text scale a surface takes: chrome beside the grid is capped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scale {
    Free,
    GridCapped,
}

impl Scale {
    /// The factor for the reported `size`.
    pub(crate) fn of(self, size: ContentSize) -> f32 {
        match self {
            Self::Free => size.factor(),
            Self::GridCapped => size.grid_capped(),
        }
    }
}

impl Tokens {
    /// The phone's tokens: `theme` when its mode is `dark`'s, else
    /// the house look in that mode, at the text size the host reported,
    /// with the observed system contrast and the host's Reduce
    /// Transparency (both in `Desk`). Cached as every `Tokens` is.
    pub(crate) fn for_phone(
        desk: &Desk,
        dark: bool,
        theme: Option<&Theme>,
        scale: Scale,
    ) -> Rc<Self> {
        let system = SYSTEM.get();
        Self::resolve(&Inputs {
            form: Form::Phone,
            square_corners: desk.settings.square_phone_corners,
            theme: theme.filter(|t| t.dark == dark).copied(),
            increased_contrast: system.increased_contrast,
            forced: system.forced,
            reduce_transparency: desk.reduce_transparency(),
            reduce_motion: system.reduce_motion,
            motion: desk.settings.motion,
            type_scale: scale.of(desk.content_size()),
            ..Inputs::system(dark)
        })
    }

    /// Whether `ground` reads as dark: what mode its controls take.
    pub(crate) fn dark_ground(ground: Color) -> bool {
        crate::theme::on_fill(ground) == Color::WHITE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_phone_reads_at_its_own_sizes() {
        let ty = ty(1.0);
        // The phone's body is 14, its label 14 and micro the HIG's 11.
        assert!((ty.body.size - 14.0).abs() < f32::EPSILON);
        assert!(ty.label.size > tok::TYPE.role.label.size);
        assert!(ty.micro.size >= 11.0);
        assert!(page_margin() >= 16.0, "a phone page margin is at least 16");
    }
}
