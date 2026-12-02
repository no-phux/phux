//! The Developer and Labs rows that are not plain toggles.

use phux_config_core::labs::Lab;
use rune::El;

use super::super::super::{ListRow, Rhythm};
use super::super::controls;
use super::Spec;
use crate::desk::Desk;
use crate::ui::tokens::Tokens;

/// A lab's switch: on as the file or the lab's default has it. Saving
/// writes `[labs]`, which every part of phux reads.
pub(super) fn lab_toggle(lab: &'static Lab, desk: &Desk, t: &Tokens) -> El {
    controls::toggle(
        controls::Toggle {
            key: format!("set-lab-{}", lab.id),
            title: lab.title,
            detail: lab.detail,
            on: desk.lab_on(lab),
            press: move |d: &mut Desk| d.toggle_lab(lab),
            enabled: true,
        },
        t,
    )
}

pub(super) fn diagnostics(spec: &Spec, desk: &Desk, t: &Tokens) -> El {
    let title = if desk.updater.copied {
        "Copied"
    } else {
        "Copy diagnostics"
    };
    ListRow::new("copy-diagnostics", title, Rhythm::form(t.touch()))
        .label("Copy diagnostics")
        .detail((spec.detail)(), t)
        .description((spec.detail)())
        .disclosure()
        .on_press_tx(|d: &mut Desk, tx| d.copy_diagnostics(tx))
        .build(t)
}
