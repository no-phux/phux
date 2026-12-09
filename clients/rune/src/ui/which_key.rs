//! The which-key panel: after a `[rune.keys]` sequence's first key and
//! `[rune] which-key-delay-ms` of waiting, the keys that can follow and
//! what each does; and, while a key mode is on, the mode's name and keys.
//! It only says: the next key acts as if the panel were not there.

use rune::{El, col, row, text};

use super::controls::{Edging, Ground, Surface};
use super::overlay::Glass;
use super::tokens::{Paint, Tier, Tokens, Voice};
use crate::desk::Desk;
use crate::keys::sequence::{Target, capitalized, key_label};

/// Rows a panel lists before it says how many more there are.
const ROWS: usize = 12;

/// What a key that starts a nested group leads to: the family its
/// commands share in the menu bar (`Window…`), or `More…` where they
/// share none.
fn group(desk: &Desk, typed: &[String], key: &str) -> String {
    let path: Vec<String> = typed.iter().cloned().chain([key.to_owned()]).collect();
    let mut families = (desk.features.keys.sequences().under(&path)).map(|target| match target {
        Target::Run(action) => desk.command_family(*action),
        _ => None,
    });
    let first = families.next().flatten();
    match first {
        Some(family) if families.all(|f| f == Some(family)) => format!("{family}…"),
        _ => "More…".to_owned(),
    }
}

/// The panel, while a sequence waits past its delay or a mode is on.
pub(super) fn view(desk: &Desk, t: &Tokens) -> Option<El> {
    let typing = &desk.features.typing;
    let sequences = desk.features.keys.sequences();
    let (heading, keys): (String, Vec<(String, String)>) = if typing.shown {
        let typed = typing.typed.iter().map(|key| key_label(key));
        let heading = format!("After {}", typed.collect::<Vec<_>>().join(" "));
        let next = sequences.followers(&typing.typed).into_iter();
        let keys = next.map(|(key, target)| {
            let what = target.map_or_else(|| group(desk, &typing.typed, &key), Target::title);
            (key_label(&key), what)
        });
        (heading, keys.collect())
    } else {
        let mode = typing.mode.as_deref()?;
        let bound = sequences.mode(mode)?.iter();
        let keys = bound.map(|(key, target)| (key_label(key), target.title()));
        (
            format!("{} mode · Esc leaves", capitalized(mode)),
            keys.collect(),
        )
    };
    let s = &t.space;
    let more = keys.len().saturating_sub(ROWS);
    let rows = keys.into_iter().take(ROWS).map(|(key, what)| {
        row()
            .gap(s.s3)
            .items_center()
            .child(
                text(key)
                    .font(t.ty.caption.medium())
                    .color(t.roles.text.text.paint())
                    .min_w(s.s6),
            )
            .child(
                text(what)
                    .font(t.ty.caption)
                    .color(t.roles.text.dim.paint()),
            )
    });
    let card = col()
        .key("which-key")
        .role("status")
        .label(heading.clone())
        .gap(s.s1)
        .px(s.s3)
        .py(s.s2)
        .continuous_corners()
        .child(
            text(heading)
                .font(t.ty.caption.medium())
                .color(t.roles.text.dim.paint()),
        )
        .children(rows)
        .children((more > 0).then(|| {
            text(format!("{more} more"))
                .font(t.ty.caption)
                .color(t.roles.text.dim.paint())
        }));
    let card = Surface::new(Tier::Floating)
        .radius(t.radius.lg)
        .ground(Ground::Glass(Glass::Toast, t.roles.layer.overlay))
        .edge(Edging::Sheen)
        .dress(card, t)
        .inert()
        .transition(super::motion::fade(t));
    Some(card.pin(None, None, Some(s.s3), Some(s.s3)))
}

#[cfg(test)]
#[path = "which_key_tests.rs"]
mod tests;
