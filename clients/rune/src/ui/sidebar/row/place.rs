//! Where a row's terminal is, cut by whole path components to the room it
//! has: `~/workspace/phux`, then `~/…/phux`, then the leaf `phux`, never a
//! path sliced mid-name (`…orkspace/phux`) or a bare `…`.

use rune::TextStyle;

use crate::ui::tokens::layout::SIDEBAR_ROW;

/// The fewest letters of a leaf worth showing behind an ellipsis.
const LEAST: &str = "mmmmmm";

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
    let trimmed = place.trim_end_matches('/');
    let parts = trimmed.rsplit_once('/');
    let (full, leaf) = parts.map_or((place, place), |(_, leaf)| (trimmed, leaf));
    if leaf == session {
        return None;
    }
    if width(full, font) <= room {
        return Some(full.to_owned());
    }
    if let Some((head, _)) = parts
        && let Some(elided) = shortened(head, leaf, room, font)
    {
        return Some(elided);
    }
    // In a narrow row, "new backstage · backstage" adds no context.
    if session.split_whitespace().next_back() == Some(leaf) {
        return None;
    }
    (width(leaf, font).min(width(LEAST, font)) <= room).then(|| leaf.to_owned())
}

fn shortened(head: &str, leaf: &str, room: f32, font: TextStyle) -> Option<String> {
    let (prefix, middle) = head.split_once('/')?;
    if middle.len() <= "…".len() {
        return None;
    }
    let elided = format!("{prefix}/…/{leaf}");
    (width(&elided, font) <= room).then_some(elided)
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
        let font = caption();
        let at = |path, room: &str| fitted(path, width(room, font), font, "work");
        assert_eq!(at("~/phux", "~/phux").as_deref(), Some("~/phux"));
        assert_eq!(at("~/phux", "phux").as_deref(), Some("phux"));
        assert_eq!(at("/usr/local/bin", "/…/bin").as_deref(), Some("/…/bin"));
        assert_eq!(at("/usr/local/bin", "bin").as_deref(), Some("bin"));
        assert_eq!(at("zsh", "zsh").as_deref(), Some("zsh"));
        assert_eq!(
            fitted(
                "~/workspace/backstage",
                width("backstage", font),
                font,
                "new backstage"
            ),
            None
        );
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
