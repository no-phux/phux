//! Where a row's terminal is, cut by whole path components to the room it
//! has: `~/workspace/phux`, then `~/…/phux`, then the leaf `phux`, never a
//! path sliced mid-name (`…orkspace/phux`) or a bare `…`.

use rune::TextStyle;

use crate::ui::tokens::layout::SIDEBAR_ROW;

/// The fewest letters of a leaf worth showing behind an ellipsis.
const LEAST: usize = 6;

#[expect(
    clippy::cast_precision_loss,
    reason = "a row's words are far shorter than f32's exact integers"
)]
fn glyphs(words: &str) -> f32 {
    words.chars().count() as f32
}

/// The width a path takes in `font`, near enough to choose between cuts.
pub(super) fn width(words: &str, font: TextStyle) -> f32 {
    glyphs(words) * font.size * SIDEBAR_ROW.path_advance
}

/// The width a row's name takes in `font`, as [`width`] for a path.
pub(super) fn name_width(words: &str, font: TextStyle) -> f32 {
    glyphs(words) * font.size * SIDEBAR_ROW.name_advance
}

/// The longest of the path's whole-component forms that fits `room`
/// points of `font`; `None` when not even the leaf does, or when the leaf
/// only repeats `session`, the name the row's session already shows.
pub(super) fn fitted(place: &str, room: f32, font: TextStyle, session: &str) -> Option<String> {
    let mut forms = forms(place);
    let leaf = forms.last()?;
    if leaf == session {
        return None;
    }
    // A leaf (or non-path detail) too long for its room still reads by its
    // end, cut from its start; a room too small for a few letters shows none.
    let least = width(&"m".repeat(LEAST), font);
    let fits = forms.iter().position(|form| width(form, font) <= room);
    match fits {
        Some(at) => forms.into_iter().nth(at),
        None if room >= least => forms.pop(),
        None => None,
    }
}

/// The path whole, then its root and leaf around an ellipsis, then the leaf
/// alone. A one-component place (`zsh`, a host) is its only form.
fn forms(place: &str) -> Vec<String> {
    let trimmed = place.trim_end_matches('/');
    let Some((head, leaf)) = trimmed.rsplit_once('/') else {
        return vec![place.to_owned()];
    };
    if leaf.is_empty() {
        return vec![place.to_owned()];
    }
    let mut forms = vec![trimmed.to_owned()];
    let root = head.split('/').next().unwrap_or_default();
    let elided = if root.is_empty() {
        format!("/…/{leaf}")
    } else {
        format!("{root}/…/{leaf}")
    };
    // `~/phux` has nothing between its root and leaf to elide.
    if head.contains('/') && elided.len() < trimmed.len() {
        forms.push(elided);
    }
    forms.push(leaf.to_owned());
    forms
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caption() -> TextStyle {
        crate::ui::tokens_for(true, None).as_ref().ty.caption
    }

    #[test]
    fn a_path_gives_up_whole_components_from_its_middle_then_its_root() {
        let font = caption();
        let full = "~/workspace/phux";
        let at = |room| fitted(full, room, font, "website");
        assert_eq!(at(width(full, font)).as_deref(), Some(full));
        assert_eq!(
            at(width("~/…/phux", font)).as_deref(),
            Some("~/…/phux"),
            "the middle goes first, whole"
        );
        assert_eq!(at(width("phux", font)).as_deref(), Some("phux"));
        assert_eq!(at(width("ph", font)), None, "never a bare ellipsis");
        assert_eq!(
            fitted(
                "~/a/nightly-release-qualification",
                width("nightly", font),
                font,
                "s"
            )
            .as_deref(),
            Some("nightly-release-qualification"),
            "a long leaf is the last resort, cut from its start as it draws"
        );
    }

    #[test]
    fn a_leaf_that_only_repeats_the_session_is_left_out() {
        let font = caption();
        assert_eq!(fitted("~/workspace/phux", 1.0e4, font, "phux"), None);
        assert_eq!(
            fitted("~/workspace/phux", 1.0e4, font, "website").as_deref(),
            Some("~/workspace/phux")
        );
    }

    #[test]
    fn short_and_rooted_paths_keep_their_shape() {
        assert_eq!(forms("~/phux"), ["~/phux", "phux"]);
        assert_eq!(forms("/usr/local/bin"), ["/usr/local/bin", "/…/bin", "bin"]);
        assert_eq!(forms("zsh"), ["zsh"]);
    }

    #[test]
    fn single_component_details_step_aside_when_room_is_too_narrow() {
        let font = caption();
        assert_eq!(
            fitted("zsh", width("zsh", font), font, "work").as_deref(),
            Some("zsh")
        );
        assert_eq!(
            fitted("Read-only mirror", width("mm", font), font, "work"),
            None,
            "never squeeze a non-path detail into a bare ellipsis"
        );
        assert_eq!(
            fitted("Read-only mirror", width("mmmmmm", font), font, "work").as_deref(),
            Some("Read-only mirror")
        );
    }
}
