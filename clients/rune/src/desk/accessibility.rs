//! The system's display preferences Rune has no API for: reduce
//! transparency and the text size.
//!
//! - macOS: `NSWorkspace.accessibilityDisplayShouldReduceTransparency`,
//!   read at launch and again whenever `AppKit` posts
//!   `NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification`, which
//!   wakes the window.
//! - iOS: the host bridge reports `UIAccessibility.isReduceTransparencyEnabled`
//!   and the `UIContentSizeCategory` through [`Desk::set_accessibility`].
//! - Android (Rune's own host): Rune's system text scale, as the nearest
//!   category ([`Desk::follow_text_scale`]).
//! - Desktop text size: macOS's Accessibility ▸ Display ▸ Text size, read
//!   with the above and whenever the app comes to the front, or the chrome's
//!   own `TextSize` preference when that is larger: one factor over every
//!   chrome role. The grid font has its own setting.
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

/// The chrome text sizes the desktop steps through: 100% to 140%, the
/// largest the gallery checks.
pub(crate) const TEXT_SCALES: [f32; 5] = [1.0, 1.1, 1.2, 1.3, 1.4];

/// Where the chrome text size is remembered.
const TEXT_SCALE_PREF: &str = "chrome_text_scale";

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

    /// The size macOS stores as `raw` (`XXXL`, `DEFAULT`): iOS's short
    /// names, with the accessibility sizes spelled `AX1` to `AX5`. They all
    /// pass the chrome's largest step, so the first stands for each.
    #[cfg(any(target_os = "macos", test))]
    fn from_macos(raw: &str) -> Self {
        if raw.starts_with("AX") {
            Self::AccessibilityMedium
        } else {
            Self::from_category(raw)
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
    /// This window's zoom, in percent, on top of saved font and interface sizes.
    pub(super) window_zoom: u16,
    /// The desktop chrome's text size, one of `TEXT_SCALES`.
    text_scale: f32,
    /// macOS's Text size as one of `TEXT_SCALES`; 1.0 elsewhere.
    system_scale: f32,
    /// The display-options change count last read (macOS); `None` before
    /// the first read.
    read: Option<u64>,
    /// A screen reader, and what it was last told (`reader`).
    reading: Reading,
}

impl Accessibility {
    pub(super) fn load(prefs: &Prefs) -> Self {
        Self {
            reduce_transparency: false,
            bold_text: false,
            content_size: ContentSize::default(),
            text_scale: snap(prefs.get::<f32>(TEXT_SCALE_PREF).unwrap_or(1.0)),
            window_zoom: 100,
            system_scale: 1.0,
            read: None,
            reading: Reading::load(prefs),
        }
    }
}

/// `scale` as the nearest step the setting offers.
fn snap(scale: f32) -> f32 {
    let distance = |s: &&f32| (**s - scale).abs();
    let nearest = TEXT_SCALES
        .iter()
        .min_by(|a, b| distance(a).total_cmp(&distance(b)));
    nearest.copied().unwrap_or(1.0)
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

    /// The desktop chrome's text size.
    pub const fn text_scale(&self) -> f32 {
        self.accessibility.text_scale
    }

    /// The one factor over every chrome type role (`Tokens::type_scale`):
    /// the phone's content size, capped beside the grid, else the larger of
    /// the desktop's text-size setting and the system's.
    pub fn type_scale(&self) -> f32 {
        if self.phone.is_some() {
            self.content_size().grid_capped()
        } else {
            self.text_scale().max(self.accessibility.system_scale)
        }
    }

    /// The system's text size on the desktop; true when its step changed.
    /// Sizes under the default keep the chrome at 100%.
    fn set_system_text_size(&mut self, size: ContentSize) -> bool {
        let scale = snap(size.factor());
        #[expect(clippy::float_cmp, reason = "both sides are snapped to the same steps")]
        let unchanged = scale == self.accessibility.system_scale;
        if unchanged {
            return false;
        }
        self.accessibility.system_scale = scale;
        self.generation += 1;
        true
    }

    /// Choose the chrome text size; it snaps to a step and is remembered.
    /// True when it changed.
    pub fn set_text_scale(&mut self, scale: f32) -> bool {
        let scale = snap(scale);
        #[expect(clippy::float_cmp, reason = "both sides are snapped to the same steps")]
        let unchanged = scale == self.accessibility.text_scale;
        if unchanged {
            return false;
        }
        self.accessibility.text_scale = scale;
        let _ = self.prefs.set(TEXT_SCALE_PREF, &scale);
        self.generation += 1;
        true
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

    /// Read the platform again when it said something changed (macOS), and
    /// listen for the next change. True when what it says changed. Tests,
    /// headless runs and the phone (whose host reports) read nothing.
    pub(super) fn follow_accessibility(&mut self) -> bool {
        if cfg!(test) || self.native.is_some() {
            return false;
        }
        let Some((changes, reduce, size)) =
            platform::read(self.waker.as_ref(), self.accessibility.read)
        else {
            return false;
        };
        self.accessibility.read = Some(changes);
        let resized = self.set_system_text_size(size);
        self.set_reduce_transparency(reduce) || resized
    }
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod platform;

/// Elsewhere the desktop has no read: transparency and text stay as they are.
#[cfg(not(target_os = "macos"))]
mod platform {
    pub(super) fn read(
        _waker: Option<&rune::Waker>,
        _read: Option<u64>,
    ) -> Option<(u64, bool, super::ContentSize)> {
        None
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

    #[test]
    fn the_desktop_follows_the_macos_text_size() {
        let mut desk = desk();
        for (raw, scale) in [
            ("XXXL", 1.4),
            ("XL", 1.1),
            ("AX3", 1.4),
            ("XXXS", 1.0),
            ("DEFAULT", 1.0),
        ] {
            desk.set_system_text_size(ContentSize::from_macos(raw));
            assert_eq!(desk.type_scale(), scale, "{raw}");
        }
        let before = version(&desk);
        assert!(desk.set_system_text_size(ContentSize::from_macos("XXL")));
        assert_ne!(version(&desk), before, "the type roles grew");
        assert!(!desk.set_system_text_size(ContentSize::from_macos("XXL")));
        assert!(desk.set_text_scale(1.4), "the larger of the two wins");
        assert_eq!(desk.type_scale(), 1.4);
    }

    #[test]
    fn the_desktop_text_size_snaps_and_is_remembered() {
        let mut desk = desk();
        assert_eq!(desk.type_scale(), 1.0);
        assert!(!desk.set_text_scale(1.0), "already the smallest");
        let before = version(&desk);
        assert!(desk.set_text_scale(1.1));
        assert_eq!(desk.text_scale(), 1.1);
        assert_ne!(version(&desk), before, "the type roles grew");
        assert!(desk.set_text_scale(9.0), "snaps to the largest");
        assert_eq!(desk.type_scale(), 1.4);
        assert!(!desk.set_text_scale(1.4));
        let remembered = Accessibility::load(&desk.prefs);
        assert_eq!(remembered.text_scale, 1.4);
    }
}
