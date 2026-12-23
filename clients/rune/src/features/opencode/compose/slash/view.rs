//! Overlay UI for the inline `/` slash command popover, anchored above
//! `session-view`'s `"composer"` using `session_view::popover::composer_popup_with`.

use std::borrow::Cow;

use rune::{Cx, El};
use session_view::palette::Pal;
use session_view::popover::{
    ComposerPopupRowRef, ComposerPopupSpec, ComposerPopupStyle, ComposerRowTrailRef,
    composer_boundary, composer_popup_with, scrim,
};

use super::{active_index, dismiss, items, pick_by_id, query};
use crate::desk::Desk;

/// Overlay layer for the open `/` slash command popover (anchored above `"composer"`).
pub(in crate::features::opencode) fn layer(desk: &Desk, p: &Pal, cx: &Cx<Desk>) -> Vec<El> {
    if query(desk).is_none() {
        return Vec::new();
    }
    let list = items(desk);
    let active = active_index(desk, &list);
    let width = cx
        .layout_with("composer", |r| {
            (r[2].is_finite() && r[2] > 0.0).then(|| r[2].round().to_bits())
        })
        .flatten()
        .map_or(320.0, |bits| f32::from_bits(bits).max(200.0));
    let boundary = composer_boundary(cx);
    let spec = ComposerPopupSpec {
        key: "opencode-slash",
        label: "Slash commands",
        empty: "No matching commands",
        width,
        boundary,
        search: None,
        section: None,
        style: ComposerPopupStyle::ListSurface,
    };
    let close = scrim::<Desk>("opencode-slash-scrim", dismiss);
    let popup = composer_popup_with::<Desk>(
        p,
        spec,
        list.len(),
        |idx| active == Some(idx),
        |idx| {
            let item = &list[idx];
            ComposerPopupRowRef {
                id: &item.id,
                key: Cow::Owned(format!("slash-{}", item.id)),
                label: Cow::Owned(format!("/{}", item.name)),
                lead: None,
                description: Cow::Borrowed(&item.description),
                trail: ComposerRowTrailRef::None,
            }
        },
        |d, id, _| {
            d.features.opencode.compose.slash.active = Some(id.to_owned());
        },
        pick_by_id,
    );
    vec![close, popup]
}
