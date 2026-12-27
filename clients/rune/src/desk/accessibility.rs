//! The system's display preferences Rune has no API for: reduce
//! transparency and the text size.
//!
//! - iOS: the host bridge reports `UIAccessibility.isReduceTransparencyEnabled`
//!   and the `UIContentSizeCategory` through [`Desk::set_accessibility`].
//! - Android (Rune's own host): Rune's system text scale, as the nearest
//!   category ([`Desk::follow_text_scale`]).
//!
//! `Tokens` hashes both into `tokens.version`, so a memo keyed on it
//! repaints when either changes.
//!
//! Whether a screen reader reads the window, and what it is told unasked,
//! live in `reader`.

use rune::prefs::Prefs;

use super::Desk;

mod reader;
use reader::Reading;

/// Chrome next to the terminal grid grows at most this much on a phone
/// (`ChromeScale.gridCapped`, mobile's rule).
pub(crate) const GRID_CAP: f32 = 1.35;

/// iOS's text-size setting, `UIContentSizeCategory`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ContentSize {
    ExtraSmall,
    Small,
    Medium,
    /// The system default.
    #[default]
    Large,
    ExtraLarge,
    ExtraExtraLarge,
    ExtraExtraExtraLarge,
    AccessibilityMedium,
    AccessibilityLarge,
    AccessibilityExtraLarge,
    AccessibilityExtraExtraLarge,
    AccessibilityExtraExtraExtraLarge,
}

impl ContentSize {
    /// The category `UIKit` names `raw` (`UIContentSizeCategory.rawValue`,
    /// `UICTContentSizeCategoryL` and so on); anything else is the default.
    pub fn from_category(raw: &str) -> Self {
        let size = raw.strip_prefix("UICTContentSizeCategory").unwrap_or(raw);
        match size {
            "XS" => Self::ExtraSmall,
            "S" => Self::Small,
            "M" => Self::Medium,
            "XL" => Self::ExtraLarge,
            "XXL" => Self::ExtraExtraLarge,
            "XXXL" => Self::ExtraExtraExtraLarge,
            "AccessibilityM" => Self::AccessibilityMedium,
            "AccessibilityL" => Self::AccessibilityLarge,
            "AccessibilityXL" => Self::AccessibilityExtraLarge,
            "AccessibilityXXL" => Self::AccessibilityExtraExtraLarge,
            "AccessibilityXXXL" => Self::AccessibilityExtraExtraExtraLarge,
            _ => Self::Large,
        }
    }

    /// The body text factor `UIFontMetrics` applies at this size: the body
    /// style's point size here over its 17 points at the default.
    pub fn factor(self) -> f32 {
        let body: f32 = match self {
            Self::ExtraSmall => 14.0,
            Self::Small => 15.0,
            Self::Medium => 16.0,
            Self::Large => 17.0,
            Self::ExtraLarge => 19.0,
            Self::ExtraExtraLarge => 21.0,
            Self::ExtraExtraExtraLarge => 23.0,
            Self::AccessibilityMedium => 28.0,
            Self::AccessibilityLarge => 33.0,
            Self::AccessibilityExtraLarge => 40.0,
            Self::AccessibilityExtraExtraLarge => 47.0,
            Self::AccessibilityExtraExtraExtraLarge => 53.0,
        };
        body / 17.0
    }

    /// The size whose body factor is nearest `scale`: Android's font
    /// scale, which names no category.
    pub fn nearest(scale: f32) -> Self {
        let distance = |size: &Self| (size.factor() - scale).abs();
        [
            Self::ExtraSmall,
            Self::Small,
            Self::Medium,
            Self::Large,
            Self::ExtraLarge,
            Self::ExtraExtraLarge,
            Self::ExtraExtraExtraLarge,
            Self::AccessibilityMedium,
            Self::AccessibilityLarge,
            Self::AccessibilityExtraLarge,
            Self::AccessibilityExtraExtraLarge,
            Self::AccessibilityExtraExtraExtraLarge,
        ]
        .into_iter()
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))
        .unwrap_or_default()
    }

    /// The factor for chrome beside the terminal grid, capped.
    pub fn grid_capped(self) -> f32 {
        self.factor().min(GRID_CAP)
    }
}

/// What the system says about transparency and text size.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Accessibility {
    reduce_transparency: bool,
    /// iOS Bold Text, as the phone's host reports it.
    bold_text: bool,
    content_size: ContentSize,
    /// A screen reader, and what it was last told (`reader`).
    reading: Reading,
}

impl Accessibility {
    pub(super) fn load(prefs: &Prefs) -> Self {
        Self {
            reduce_transparency: false,
            bold_text: false,
            content_size: ContentSize::default(),
            reading: Reading::load(prefs),
        }
    }
}

impl Desk {
    /// Glass draws opaque: the system asks for less transparency.
    pub const fn reduce_transparency(&self) -> bool {
        self.accessibility.reduce_transparency
    }

    /// The phone's text-size category, as the host last reported it.
    pub const fn content_size(&self) -> ContentSize {
        self.accessibility.content_size
    }

    /// The one factor over every chrome type role (`Tokens::type_scale`):
    /// the phone's content size, capped beside the grid.
    pub fn type_scale(&self) -> f32 {
        self.content_size().grid_capped()
    }

    /// The phone host's report: Reduce Transparency and the
    /// `UIContentSizeCategory` raw value. True when either changed, so the
    /// bridge runs the view.
    pub fn set_accessibility(&mut self, reduce_transparency: bool, content_size: &str) -> bool {
        let size = ContentSize::from_category(content_size);
        let changed = self.set_reduce_transparency(reduce_transparency)
            || (size != self.accessibility.content_size);
        if changed {
            self.accessibility.content_size = size;
            self.generation += 1;
        }
        changed
    }

    /// Rune's system text scale, under Rune's own host (Android), whose
    /// system reports a factor rather than a category. True when the size
    /// changed.
    pub(crate) fn follow_text_scale(&mut self, scale: f32) -> bool {
        let size = ContentSize::nearest(scale);
        if size == self.accessibility.content_size {
            return false;
        }
        self.accessibility.content_size = size;
        self.generation += 1;
        true
    }

    /// iOS Bold Text: the chrome's type a stop heavier. The terminal's
    /// own font stays the font setting's.
    pub const fn bold_text(&self) -> bool {
        self.accessibility.bold_text
    }

    /// The phone host's Bold Text; true when it changed.
    pub const fn set_bold_text(&mut self, on: bool) -> bool {
        if on == self.accessibility.bold_text {
            return false;
        }
        self.accessibility.bold_text = on;
        self.generation += 1;
        true
    }

    /// The system's reduce-transparency setting; true when it changed.
    pub(crate) const fn set_reduce_transparency(&mut self, on: bool) -> bool {
        if on == self.accessibility.reduce_transparency {
            return false;
        }
        self.accessibility.reduce_transparency = on;
        self.generation += 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::ui::tokens::{Inputs, Tokens};

    use crate::test_support::window as desk;

    /// The tokens a window draws with for what `desk` read.
    fn version(desk: &Desk) -> u64 {
        Tokens::resolve(&Inputs {
            reduce_transparency: desk.reduce_transparency(),
            type_scale: desk.type_scale(),
            ..Inputs::system(true)
        })
        .version
    }

    #[test]
    fn the_reduce_transparency_toggle_changes_the_tokens_version() {
        let mut desk = desk();
        let before = version(&desk);
        assert!(desk.set_reduce_transparency(true));
        let reduced = version(&desk);
        assert_ne!(before, reduced, "memos keyed on the version repaint");
        assert!(!desk.set_reduce_transparency(true), "no change twice");
        assert!(desk.set_reduce_transparency(false));
        assert_eq!(version(&desk), before, "back to the same tokens");
    }

    #[test]
    fn the_phone_host_reports_transparency_and_text_size() {
        let mut desk = desk().with_phone(true);
        let before = version(&desk);
        assert!(desk.set_accessibility(true, "UICTContentSizeCategoryAccessibilityXXXL"));
        assert!(desk.reduce_transparency());
        assert_eq!(
            desk.content_size(),
            ContentSize::AccessibilityExtraExtraExtraLarge
        );
        assert_eq!(desk.type_scale(), GRID_CAP, "capped beside the grid");
        assert_ne!(version(&desk), before);
        assert!(!desk.set_accessibility(true, "UICTContentSizeCategoryAccessibilityXXXL"));
        assert!(desk.set_accessibility(true, "UICTContentSizeCategoryM"));
        assert!(desk.type_scale() < 1.0, "smaller than the default");
    }

    #[test]
    fn the_phone_host_reports_bold_text_and_its_tokens_follow() {
        use crate::ui::tokens::phone::Scale;
        let mut desk = desk().with_phone(true);
        let plain = Tokens::for_phone(&desk, true, None, Scale::Free);
        assert!(desk.set_bold_text(true));
        assert!(!desk.set_bold_text(true), "no change twice");
        let bold = Tokens::for_phone(&desk, true, None, Scale::Free);
        assert_ne!(plain.version, bold.version, "memos keyed on it rebuild");
        assert!(bold.phone.body.weight > plain.phone.body.weight);
    }

    #[test]
    fn content_sizes_follow_uikit_body_sizes() {
        assert_eq!(
            ContentSize::from_category("UICTContentSizeCategoryL").factor(),
            1.0
        );
        assert_eq!(ContentSize::from_category("nonsense"), ContentSize::Large);
        assert_eq!(ContentSize::from_category("XS"), ContentSize::ExtraSmall);
        let xl = ContentSize::from_category("UICTContentSizeCategoryXL").factor();
        assert!((xl - 19.0 / 17.0).abs() < 1e-6);
        assert!(ContentSize::AccessibilityMedium.factor() > GRID_CAP);
        assert_eq!(ContentSize::AccessibilityMedium.grid_capped(), GRID_CAP);
    }
}
