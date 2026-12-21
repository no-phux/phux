//! The Developer and Labs rows that are not plain toggles.

use phux_config_core::labs::{Lab, PLUGIN_UI, PREDICTIVE_ECHO};
use rune::{El, LiveRegion};

use super::super::super::{ListRow, Rhythm};
use super::super::controls;
use super::Spec;
use crate::desk::Desk;
use crate::ui::tokens::Tokens;

/// Display and search must explain the same platform-specific default.
pub(super) fn lab_detail(lab: &'static Lab, desk: &Desk) -> &'static str {
    if lab.id == PREDICTIVE_ECHO && desk.native.is_some() {
        "Shows your typing before the computer confirms it. Off by default on this \
         phone. Turn on for quicker feedback on a slow connection; it can briefly \
         show text a program hides, such as a password."
    } else if lab.id == PLUGIN_UI && desk.native.is_some() {
        "Lets plugins add sections, title bar items and commands, once you allow what \
         each one asks for. Off by default."
    } else {
        lab.detail
    }
}

/// A lab's switch: on as the file or the lab's default has it. Saving
/// writes `[labs]`, which every part of phux reads.
pub(super) fn lab_toggle(lab: &'static Lab, desk: &Desk, t: &Tokens) -> El {
    controls::toggle(
        controls::Toggle {
            key: format!("set-lab-{}", lab.id),
            title: lab.title,
            detail: lab_detail(lab, desk),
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
        .detail((spec.detail)(desk), t)
        .description((spec.detail)(desk))
        .on_press_tx(|d: &mut Desk, tx| {
            d.copy_diagnostics(tx);
            tx.announce("Copied diagnostics", LiveRegion::Polite);
        })
        .build(t)
}
