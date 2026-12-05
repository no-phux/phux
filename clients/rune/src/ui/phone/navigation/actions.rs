//! Terminal actions: grouped touch lists with an icon per row.
use crate::ui::tokens::Voice;
use phux_design::State;
use rune::{El, col, el, row, text};

use super::{Desk, Look, card, control, grid};
use crate::keys::{self, Shortcut};
use crate::ui::icons;
use crate::ui::tokens::Paint;

/// Terminal actions as grouped lists: making, finding, naming, going
/// elsewhere, and closing on its own at the end in the failure tone.
pub(super) fn actions(desk: &Desk, p: &Look) -> El {
    /// The Inbox, Computers and Settings group, which What's new ends.
    const NEWS_GROUP: usize = 3;
    const GROUPS: [&[Shortcut]; 5] = [
        &[Shortcut::NewTerminal, Shortcut::NewSession],
        &[Shortcut::Find, Shortcut::SplitRight, Shortcut::SplitDown],
        &[Shortcut::RenameTab, Shortcut::RenameSession],
        &[Shortcut::Inbox, Shortcut::Machines, Shortcut::Settings],
        &[
            Shortcut::CloseTerminal,
            Shortcut::CloseTab,
            Shortcut::CloseSession,
        ],
    ];
    let s = &p.space;
    let mut list = col()
        .w_full()
        .px(grid::margin())
        .pt(s.s2)
        .pb(s.s3)
        .gap(grid::block_gap(p));
    for (index, group) in GROUPS.iter().enumerate() {
        let mut rows = if index == 0 {
            canvas_actions(desk, p)
        } else {
            Vec::new()
        };
        rows.extend(group.iter().map(|&action| action_row(desk, action, p)));
        // What's new joins the places the app keeps: the top bar has no
        // bell of its own, and ⋯ carries its unread dot.
        if index == NEWS_GROUP {
            rows.push(news_row(desk, p));
        }
        list = list.child(card(rows, p));
    }
    let close = super::dock::close(desk, p);
    // As on Sessions, accessibility-sized controls scroll together instead
    // of pinning a tall footer over a viewport smaller than one complete row.
    // The shared header's Close remains outside the list.
    let (list, foot) = if p.large_text() {
        (list.child(close), None)
    } else {
        (
            list,
            Some(
                row()
                    .w_full()
                    .px(grid::margin())
                    .pt(s.s1)
                    .center()
                    .child(close),
            ),
        )
    };
    let scroller = col()
        .key("phone-actions-list")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        })
        .scroll_edge_fade(s.s4)
        .scroll_margin(s.s6)
        .child(list);
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .pb(s.s3)
        .child(crate::ui::phone::swipe_list(
            desk,
            scroller,
            crate::desk::phone::dismiss::Away::Sheet(crate::desk::phone::navigation::Page::Actions),
        ))
        .children(foot)
}

/// Keep every canvas action reachable without leaving controls over the grid.
fn canvas_actions(desk: &Desk, p: &Look) -> Vec<El> {
    let mut rows = Vec::new();
    if desk.shown_resource().is_some() {
        if desk.phone_has_splits() {
            rows.push(canvas_action(
                "phone-pane-picker",
                "Choose pane",
                &icons::SESSIONS,
                p,
                |d, tx| {
                    d.close_phone_navigation();
                    d.phone_picker();
                    tx.blur();
                },
            ));
        }
        if desk.keyboard().is_some_and(|(_, view)| view.is_some()) {
            let key = "phone-show-keyboard";
            let label = "Show keyboard";
            let keyboard = canvas_action(key, label, &icons::KEYBOARD_SHOW, p, |d, tx| {
                d.close_phone_navigation();
                // UIKit can hide its keyboard while Rune still wants it.
                // An explicit request must show it, not toggle that intent off.
                if let Some(phone) = &mut d.phone {
                    phone.keyboard = true;
                }
                tx.blur();
            });
            rows.push(crate::ui::phone::hosted(
                desk,
                keyboard,
                crate::mobile::Control::painted(key, label, true),
            ));
            if desk.phone.as_ref().is_some_and(|phone| !phone.keyboard)
                && desk.composer_terminal_owner().is_some()
            {
                rows.push(canvas_action(
                    "phone-show-composer",
                    "Show composer",
                    &icons::PENCIL,
                    p,
                    |d, tx| {
                        d.close_phone_navigation();
                        d.toggle_composer(tx);
                    },
                ));
            }
        }
    }
    rows.push(canvas_action(
        "phone-show-commands",
        "Commands",
        &icons::COMMAND,
        p,
        Desk::phone_commands,
    ));
    rows
}

fn canvas_action(
    key: &str,
    label: &str,
    icon: &'static rune::Icon,
    p: &Look,
    action: impl Fn(&mut Desk, &mut rune::Tx) + Clone + 'static,
) -> El {
    let body = row()
        .w_full()
        .gap(p.space.s2)
        .items_start()
        .child(lead_icon(icon, p.roles.text.dim.paint(), p))
        .child(
            text(label.to_owned())
                .grow(1.0)
                .min_w(0.0)
                .font(p.phone.label.medium())
                .color(p.roles.text.text.paint())
                .wrap()
                .a11y_hidden(),
        );
    control(key, label, p, action)
        .w_full()
        .px(grid::inset(p))
        .py(p.space.s1)
        .child(body)
}

/// An action's icon in the rows' leading column.
fn lead_icon(icon: &'static rune::Icon, ink: rune::Color, p: &Look) -> El {
    grid::lead_slot(
        rune::icon(icon, grid::glyph(p)).color(ink),
        p.phone.label.line_px(),
        p,
    )
    .a11y_hidden()
}

/// What's new, with the unread dot ⋯ carried on the terminal.
fn news_row(desk: &Desk, p: &Look) -> El {
    let unread = desk.news.unread;
    let s = &p.space;
    let body = row()
        .w_full()
        .gap(s.s2)
        .items_start()
        .child(lead_icon(&icons::BELL, p.roles.text.dim.paint(), p))
        .child(
            text("What's new")
                .grow(1.0)
                .min_w(0.0)
                .font(p.phone.label.medium())
                .color(p.roles.text.text.paint())
                .wrap()
                .shrink()
                .a11y_hidden(),
        )
        // The unread dot sits where a row's chevron or check would.
        .child(grid::trail_slot(
            unread.then(|| {
                el().size(s.s2, s.s2)
                    .radius(s.s1)
                    .fill(crate::ui::news::unread_tone(p))
            }),
            p.phone.label.line_px(),
            p,
        ));
    control(
        "phone-action-news",
        crate::ui::news::bell_name(desk),
        p,
        |d: &mut Desk, tx| d.phone_news(tx),
    )
    .w_full()
    .px(grid::inset(p))
    .py(s.s1)
    .child(body)
}

/// Availability follows each action's real target, not merely the terminal
/// currently painted. An empty keyed session can still be closed.
fn action_disabled(desk: &Desk, action: Shortcut) -> bool {
    match action {
        Shortcut::CloseTab => !desk.connection.tabs.list.iter().any(|t| t.active),
        Shortcut::CloseSession => !selected_session_keyed(desk),
        Shortcut::Find
        | Shortcut::SplitRight
        | Shortcut::SplitDown
        | Shortcut::RenameTab
        | Shortcut::CloseTerminal => desk.connection.shown.is_none(),
        _ => false,
    }
}

fn selected_session_keyed(desk: &Desk) -> bool {
    let selected = desk
        .connection
        .client
        .as_ref()
        .and_then(|c| c.selected_session());
    desk.connection.topology.as_ref().is_some_and(|t| {
        t.sessions
            .iter()
            .any(|s| Some(s.id) == selected && s.key.is_some())
    })
}

/// An action's row, led by the glyph the palette gives the same command.
fn action_row(desk: &Desk, action: Shortcut, p: &Look) -> El {
    let icon = crate::ui::palette::action_mark(action);
    let Some(command) = keys::command(action) else {
        return el();
    };
    let destructive = action.destructive();
    let disabled = action_disabled(desk, action);
    let ink = match (disabled, destructive) {
        (true, _) => p.roles.text.faint.paint(),
        (false, true) => p.status.state(State::Failed).tone.ink,
        (false, false) => p.roles.text.text.paint(),
    };
    let glyph_ink = if disabled || destructive {
        ink
    } else {
        p.roles.text.dim.paint()
    };
    // The whole body remains centred in the touch target. Its marks follow
    // the first line without changing padding when an intermediate size wraps.
    let body = row()
        .w_full()
        .gap(p.space.s2)
        .items_start()
        .child(lead_icon(icon, glyph_ink, p))
        .child(
            text(command.title.to_owned())
                .grow(1.0)
                .min_w(0.0)
                .shrink()
                .font(p.phone.label.medium())
                .color(ink)
                .wrap()
                .a11y_hidden(),
        );
    let row = control(
        &format!("phone-action-{action:?}"),
        command.title,
        p,
        move |d, tx| d.phone_action(action, tx),
    )
    .w_full()
    .px(grid::inset(p))
    .py(p.space.s1)
    .child(body);
    if disabled { row.inert() } else { row }
}
