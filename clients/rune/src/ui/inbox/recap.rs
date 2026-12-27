//! A finished agent's card says what its turn did: its own last message,
//! and how many files its working directory changed (`phux.recap/v1`).

use rune::{El, col, text};

use super::{Tokens, Waiting, words_font};
use crate::ui::tokens::Paint;

/// The recap's lines, keyed `recap-{terminal}`; none before a turn stopped.
pub(super) fn lines(waiting: &Waiting, t: &Tokens) -> Option<El> {
    let recap = waiting.recap.as_ref()?;
    let r = &t.roles;
    let id = &waiting.terminal;
    let message = (!recap.message.trim().is_empty()).then(|| {
        text(recap.message.clone())
            .font(words_font(t))
            .color(r.text.text.paint())
            .wrap()
    });
    let diff = (recap.diff.as_ref())
        .and_then(phux_client_core::recap::DiffStat::words)
        .map(|words| {
            text(words)
                .key(format!("recap-diff-{id}"))
                .font(t.ty.mono_caption)
                .color(r.text.dim.paint())
        });
    Some(
        col()
            .key(format!("recap-{id}"))
            .w_full()
            .gap(t.space.s1)
            .children(message)
            .children(diff),
    )
}
