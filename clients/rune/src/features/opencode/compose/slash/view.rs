//! Overlay UI for the inline `/` slash command popover, anchored above
//! `session-view`'s `"composer"` using `session_view::popover::composer_popup`.

use rune::{Cx, El};
use session_view::composer::ComposerHost as _;
use session_view::palette::Pal;
use session_view::popover::{
    ComposerPopupRow, ComposerPopupSpec, ComposerPopupStyle, ComposerRowTrail, composer_boundary,
    composer_popup, scrim,
};

use super::{active_id, items, pick_by_id, query};
use crate::desk::Desk;

/// Overlay layer for the open `/` slash command popover (anchored above `"composer"`).
pub(in crate::features::opencode) fn layer(desk: &Desk, p: &Pal, cx: &Cx<Desk>) -> Vec<El> {
    if query(desk).is_none() {
        return Vec::new();
    }
    let list = items(desk);
    let active = active_id(desk, &list);
    let width = cx
        .layout_size("composer")
        .map_or(320.0, |[w, _]| w.max(200.0));
    let boundary = composer_boundary(cx);
    let rows: Vec<ComposerPopupRow> = list
        .into_iter()
        .map(|item| ComposerPopupRow {
            key: format!("slash-{}", item.id),
            id: item.id,
            label: format!("/{}", item.name),
            lead: None,
            description: item.description,
            trail: ComposerRowTrail::None,
        })
        .collect();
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
    let close = scrim::<Desk>("opencode-slash-scrim", |d, _| {
        let draft = d.composer_edit().text.clone();
        d.features.opencode.compose.slash.dismissed = Some(draft);
        d.features.opencode.compose.slash.active = None;
    });
    let popup = composer_popup::<Desk>(
        p,
        spec,
        rows,
        active.as_deref(),
        |d, id, _| {
            d.features.opencode.compose.slash.active = Some(id.to_owned());
        },
        |d, id, tx| {
            pick_by_id(d, id, tx);
        },
    );
    vec![close, popup]
}
