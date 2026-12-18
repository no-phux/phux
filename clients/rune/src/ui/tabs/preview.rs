//! A tab's hover preview: a small card under the tab the pointer rests on
//! (`desk/tabs/strip/preview.rs` keeps time), telling what phux knows of
//! it: its name and chord, its loudest state, what runs in it and where.
//! It takes the place of the tab's tooltip, so the two never stack.

use std::collections::HashMap;

use phux_protocol::ids::ResourceId;
use rune::{Align, El, Icon, Side, col, row, text};

use crate::activity::Mark;
use crate::addressable::Addressable;
use crate::desk::{Desk, Tab};
use crate::keys::{Keymap, Shortcut};
use crate::ui::controls::{Ground, Surface};
use crate::ui::item::Item;
use crate::ui::state_marks::face;
use crate::ui::tokens::layout::TABS;
use crate::ui::tokens::{Paint, Tier, Tokens};
use crate::ui::{element_keys, icons, motion};

/// The card's key, as tests and automation find it.
pub(in crate::ui) const KEY: &str = "tab-preview";

/// The chord that reaches the tab at `index`, as its tooltip offered it.
fn chord(keys: &Keymap, index: usize) -> Option<String> {
    let n = u8::try_from(index).ok().filter(|i| *i < 9)?;
    Some(keys.hint(Shortcut::Tab(n))).filter(|hint| !hint.is_empty())
}

/// The tab's chord for assistive technology, which its tooltip carried
/// before the preview took the tooltip's place.
pub(super) fn described(keys: &Keymap, base: El, label: &str, index: usize) -> El {
    match chord(keys, index) {
        Some(hint) => base
            .description(format!("{label} ({hint})"))
            .shortcut_hint(hint),
        None => base,
    }
}

/// Mount the preview of the tab the pointer rested on, if one shows, in
/// the kit layer above the window: never among the panes.
pub(super) fn mount(desk: &Desk, all: &HashMap<&ResourceId, &Addressable>, t: &Tokens) {
    let Some(id) = desk.tab_preview() else {
        return;
    };
    let tabs = &desk.connection.tabs.list;
    let Some((index, tab)) = tabs.iter().enumerate().find(|(_, tab)| tab.id == id) else {
        return;
    };
    crate::ui::kit_overlay(card(desk, index, tab, all, t));
}

/// One quiet line of the card: a glyph and its words.
fn line(glyph: &'static Icon, words: String, ink: rune::Color, t: &Tokens) -> El {
    row()
        .gap(t.space.s1)
        .items_center()
        .child(rune::icon(glyph, t.icon.size.xs).color(ink))
        .child(
            text(words)
                .font(t.ty.caption)
                .color(t.roles.text.dim.paint())
                .truncate_middle()
                .grow(1.0)
                .min_w(0.0),
        )
}

/// What runs in the pane the tab is named after: the agent working in it,
/// else its foreground program while one runs.
fn running(desk: &Desk, lead: &Addressable, tool: Option<&str>) -> Option<String> {
    if let Some(tool) = tool {
        return Some(crate::onboarding::agent_name(tool));
    }
    if desk.vouched_idle(&lead.id) {
        return None;
    }
    let topology = desk.connection.topology.as_ref()?;
    topology.pane(&lead.id)?.foreground.clone()
}

fn card(
    desk: &Desk,
    index: usize,
    tab: &Tab,
    all: &HashMap<&ResourceId, &Addressable>,
    t: &Tokens,
) -> El {
    let s = &t.space;
    let ground = t.roles.layer.overlay.paint();
    let item = Item::of_tab(tab, all);
    let lead = item.as_ref().map(|item| item.lead(&desk.activities));
    let presentation = lead.map(|lead| lead.presentation(desk));
    let mark = (item.as_ref()).and_then(|item| item.loudest(&desk.activities));
    let members = item.as_ref().map_or(0, |item| item.members().len());
    let tile = (presentation.as_ref()).map(|p| {
        crate::ui::tile::tile(&p.identity, mark.unwrap_or(Mark::None), members, ground, t)
    });
    let name = text(super::navigation_label(desk, tab, all))
        .font(t.ty.label)
        .color(t.roles.text.text.paint())
        .max_lines(2)
        .grow(1.0)
        .min_w(0.0);
    let keys = chord(&desk.features.keys, index).map(|hint| {
        text(hint)
            .font(t.ty.caption)
            .color(t.roles.text.faint.paint())
    });
    let header = row()
        .gap(s.s2)
        .items_center()
        .children(tile)
        .child(name)
        .children(keys);
    let state = mark.map(|mark| face(mark, t)).and_then(|face| {
        let word = crate::keys::sequence::capitalized(face.word?);
        Some(line(face.icon, word, face.ink, t))
    });
    let tool = presentation
        .as_ref()
        .and_then(|p| p.identity.tool.as_deref());
    let runs = lead.and_then(|lead| running(desk, lead, tool));
    let runs = runs.map(|runs| match members {
        0 | 1 => runs,
        n => format!("{runs} · {n} panes"),
    });
    let dim = t.roles.text.faint.paint();
    let runs = runs.map(|runs| line(&icons::PROMPT, runs, dim, t));
    let cwd = (lead.and_then(Addressable::cwd)).map(|cwd| {
        line(
            &icons::FOLDER,
            phux_client_core::pane_label::home_path(cwd),
            dim,
            t,
        )
    });
    let body = col()
        .key(KEY)
        .w(TABS.preview_w)
        .padding(s.s3)
        .gap(s.s1)
        .child(header)
        .children(state)
        .children(runs)
        .children(cwd);
    let card = Surface::new(Tier::Raised)
        .radius(t.radius.sm)
        .ground(Ground::Fill(ground))
        .dress(body, t);
    // It only tells: the pointer and the reader keep the tab, which
    // already speaks its state.
    card.anchored(element_keys::tab(index), Side::Bottom, Align::Start, s.s1)
        .inert()
        .a11y_hidden()
        // From one tab to the next it moves and relabels at once, as a
        // tooltip does; it comes and goes by a fade, whole under Reduce
        // Motion.
        .instant_changes()
        .transition(motion::fade(t))
}
