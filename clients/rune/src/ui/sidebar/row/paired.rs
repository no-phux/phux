//! Alternate view action alongside the existing terminal row.
use super::*;

pub(in crate::ui::sidebar) fn paired(
    desk: &Desk,
    mut pane: Row<'_>,
    child: &crate::addressable::Addressable,
    merged: Option<&Header<'_>>,
    t: &Tokens,
) -> El {
    let id = child.id.clone();
    let identity = child.agent.clone();
    let selected = desk.selection_target() == Some(&id);
    pane.selected &= !selected;
    pane.place = Some(std::mem::replace(&mut pane.name, child.label.clone()));
    let open = crate::ui::button(
        element_keys::sidebar_row(&id),
        "OpenCode",
        rune_kit::ButtonVariant::Ghost,
        crate::ui::Size::SMALL,
        t,
    )
    .label(format!("OpenCode · {}", child.label))
    .focus_selected(selected)
    .on_press(move |d: &mut Desk, tx: &mut rune::Tx| {
        if let Some(target) = d.addressable_of(&id)
            && target.agent == identity
        {
            let tab = d.shown_tab();
            d.show(&id, &target.session);
            d.land_tab_change(tab, tx);
            return_from_sidebar(d, tx);
        }
    });
    row()
        .w_full()
        .items_center()
        .child(draw(&pane, merged, t).w(0.0).grow(1.0).min_w(0.0))
        .child(if selected {
            crate::ui::lifted(open, t)
        } else {
            open
        })
}
