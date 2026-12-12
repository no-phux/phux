//! A session header discloses its panes. A hold on the header opens session
//! actions, including Open; a hold on a pane opens its own menu.
use crate::ui::tokens::Voice;
use rune::{El, col, row, text};

use super::resource::Place;
use super::{Desk, Look, card, control, grid, resource_row};
use crate::addressable::Addressable;
use crate::desk::phone::navigation::Held;
use crate::ui::tokens::Paint;
use crate::ui::{element_keys, icons};

/// A local session as its section heads it: what the header names, counts
/// and folds. The counts are the panes', as the sidebar's header counts them.
pub(super) struct Heading<'a> {
    pub(super) id: u32,
    pub(super) current: bool,
    pub(super) searching: bool,
    pub(super) name: &'a str,
    /// Its `[[sessions]]` colour.
    pub(super) color: Option<u32>,
    /// A linked worktree of its project.
    pub(super) linked: bool,
    pub(super) panes: usize,
    pub(super) working: usize,
    pub(super) waiting: usize,
    /// Its fold path and whether it is folded; `None` while searching
    /// (every match shows, and nothing offers to fold) or with no panes.
    pub(super) fold: Option<(String, bool)>,
}

/// A session's header over `body`, the cards of its panes.
pub(super) fn session_section(desk: &Desk, heading: &Heading<'_>, body: Vec<El>, p: &Look) -> El {
    // Its panes listed (open, or every match of a search) or not: the
    // disclosure says which, whatever the fold store holds.
    let listed = !body.is_empty();
    col()
        .key(element_keys::phone_session_section(heading.id))
        .w_full()
        .gap(p.space.s1)
        .child(session_header(desk, heading, listed, p))
        .children(body)
}

/// Panes as one grouped card, an inset hairline between rows.
pub(super) fn rows(desk: &Desk, resources: &[&Addressable], place: Place, p: &Look) -> El {
    card(
        resources
            .iter()
            .map(|resource| resource_row(desk, resource, place, p)),
        p,
    )
}

/// One summary line: where you are, how big it is, what is moving.
/// Attention has its own mark and count, so it is not repeated here.
fn summary(heading: &Heading<'_>, panes: &str) -> String {
    let mut summary = Vec::new();
    if heading.current {
        summary.push("Current".to_owned());
    }
    summary.push(panes.to_owned());
    if heading.working > 0 {
        summary.push(format!("{} working", heading.working));
    }
    summary.join(" · ")
}

fn session_header(desk: &Desk, heading: &Heading<'_>, listed: bool, p: &Look) -> El {
    let s = &p.space;
    let id = heading.id;
    let panes = phux_design::plural("count.panes", heading.panes as u64).unwrap_or_default();
    let current = heading.current;
    let attention =
        phux_design::plural("count.needs_you", heading.waiting as u64).unwrap_or_default();
    let label = format!(
        "{} · {panes}{} · {attention}",
        heading.name,
        if current { " · current session" } else { "" },
    );
    let marks = crate::ui::sidebar::session_marks(
        None,
        heading.color,
        heading.linked,
        p.roles.layer.ground.paint(),
        p,
    );
    let mut title =
        heading_title(heading.name.to_owned(), p).key(format!("phone-session-title-{id}"));
    if current {
        title = title.color(p.roles.accent.accent_text.paint());
    }
    let (name, fold) = (heading.name.to_owned(), heading.fold.clone());
    let press = move |d: &mut Desk, _: &mut rune::Tx| match &fold {
        Some((path, folded)) => d.toggle_fold(path, *folded),
        None => d.phone_session(&name),
    };
    let header = control(&element_keys::phone_session(id), &label, p, press.clone())
        .on_secondary_press_local(move |d: &mut Desk, event, tx| {
            let at = [event.window_x, event.window_y];
            d.open_phone_menu(Held::Session(id), element_keys::phone_session(id), at, tx);
        });
    let body = heading_body(
        row()
            .w_full()
            .gap(s.s2)
            .items_center()
            .child(title.shrink())
            .children(marks),
        // These totals describe the whole session, not the matching rows.
        // At AX sizes they can push the first match off the screen entirely.
        (!heading.searching).then(|| summary(heading, &panes)),
        p,
    );
    // The disclosure takes the trailing column every heading's does, with
    // + and ⋯ before it, so the header's own padding ends at them.
    let waiting = if heading.searching {
        0
    } else {
        heading.waiting
    };
    let header = with_count(heading_frame(header, p).pr(0.0), body, waiting, p);
    let folded = heading.fold.as_ref().map(|(_, folded)| *folded);
    let header = match folded {
        Some(folded) => header.expanded(!folded),
        None => header,
    };
    // Points down over listed panes (open, or a search's matches), right
    // where a press opens the session instead.
    let disclosure = disclosure(id, folded.unwrap_or(!listed), press, p);
    // Folded, the current session's header stands for its current pane.
    let header = if current && folded == Some(true) {
        super::resource::where_you_are(header)
    } else {
        header
    };
    header_actions(desk, heading, header, disclosure, p)
}

fn header_actions(desk: &Desk, heading: &Heading<'_>, header: El, disclosure: El, p: &Look) -> El {
    let id = heading.id;
    let header_row = row()
        .key(format!("phone-session-header-{id}"))
        .w_full()
        .items_center()
        .pr(grid::clear_inset(p));
    let add = desk
        .settings
        .session_actions
        .then(|| new_pane(desk, id, heading.name, p));
    // At accessibility sizes three adjacent buttons can leave less than
    // half a phone for the name. Give actions their own trailing line.
    if p.large_text() {
        return header_row.flex_wrap().child(header.w_full()).child(
            row()
                .w_full()
                .justify_end()
                .children(add)
                .child(more(id, heading.name, p))
                .child(disclosure),
        );
    }
    header_row
        .child(header.grow(1.0).min_w(0.0))
        .children(add)
        .child(more(id, heading.name, p))
        .child(disclosure)
}

/// A session header's disclosure on the trailing column, centred there as
/// every heading's is, in a touch target of its own that presses as the
/// header does. The header is the one button a screen reader or the Tab
/// key reaches; this is a larger place for the thumb.
fn disclosure(
    id: u32,
    points_right: bool,
    press: impl Fn(&mut Desk, &mut rune::Tx) + Clone + 'static,
    p: &Look,
) -> El {
    let mark = crate::ui::rows::disclosure(points_right, grid::trail_mark(p), p)
        .key(format!("phone-session-disclosure-mark-{id}"));
    crate::ui::pressable(format!("phone-session-disclosure-{id}"), p)
        .size(p.space.touch_min, p.space.touch_min)
        .radius(p.radius.full)
        .center()
        .on_press_tx(press)
        .child(mark)
        .a11y_hidden()
}

/// Creation is a separate target: it neither folds the heading nor needs
/// a long press. Reuse the correlated session verb and its cwd policy.
fn new_pane(desk: &Desk, id: u32, name: &str, p: &Look) -> El {
    super::super::inline_button(
        desk,
        &format!("phone-session-add-{id}"),
        &format!("New pane in {name}"),
        &icons::PLUS,
        p,
    )
    .focusable(true)
    .on_press(move |d: &mut Desk| {
        d.phone_held_pick(
            Held::Session(id),
            crate::desk::phone::navigation::Verb::NewPane,
        );
    })
    .on_key(move |d: &mut Desk, event, _| {
        if event.key == rune::Key::Enter || event.key == rune::Key::Text(" ".into()) {
            d.phone_held_pick(
                Held::Session(id),
                crate::desk::phone::navigation::Verb::NewPane,
            );
            true
        } else {
            false
        }
    })
}

/// The session's menu in plain sight: the verbs a hold on its header
/// opens (Open, New pane, Fold, Rename, Close session), one tap away.
fn more(id: u32, name: &str, p: &Look) -> El {
    let key = format!("phone-session-more-{id}");
    let row = key.clone();
    control(&key, &format!("More for {name}"), p, move |d, tx| {
        d.open_phone_more(Held::Session(id), row.clone(), tx);
    })
    .px(0.0)
    .center()
    .radius(p.radius.full)
    .child(
        rune::icon(&icons::MORE, p.icon.grid)
            .color(p.roles.text.dim.paint())
            .a11y_hidden(),
    )
}

/// A group's heading that folds what it holds (a machine, a project, a
/// state, a kind, or the quiet sessions): its `title` over an optional
/// summary, what needs you under it, and the disclosure. A press folds or
/// opens the group at `path`, which is `folded` now.
pub(super) fn fold_heading(
    key: &str,
    label: &str,
    title: El,
    summary: Option<String>,
    waiting: usize,
    (path, folded): (String, bool),
    p: &Look,
) -> El {
    let press = control(key, label, p, move |d, _| d.toggle_fold(&path, folded));
    let frame = heading_row(press, p).expanded(!folded);
    with_count(frame, heading_body(title, summary, p), waiting, p).child(chevron(folded, p))
}

/// Every section heading's frame: on the card's content inset, a touch row
/// tall, its trailing marks on the rows' trailing column.
pub(super) fn heading_row(heading: El, p: &Look) -> El {
    heading_frame(heading, p).w_full()
}

/// [`heading_row`] without its width, to share a row with a control.
fn heading_frame(heading: El, p: &Look) -> El {
    heading
        .min_h(p.space.touch_min)
        .px(grid::inset(p))
        .py(p.space.s1)
        .gap(p.space.s2)
        .items_center()
}

/// A section's name, as every section heading sets it.
/// One line at ordinary sizes, as a system list cuts a long name; whole,
/// wrapped, at the accessibility sizes, where one line holds a word.
pub(super) fn heading_title(title: String, p: &Look) -> El {
    let title = text(title)
        .font(p.phone.body.semibold())
        .color(p.roles.text.text.paint())
        .min_w(0.0)
        .a11y_hidden();
    if p.large_text() {
        title.wrap_anywhere()
    } else {
        title.truncate()
    }
}

/// Whether a heading's attention count sits under its name rather than on
/// the trailing column: at the accessibility sizes, where a column beside
/// the name would break even a two-word name across lines.
fn count_under(p: &Look) -> bool {
    p.large_text()
}

/// `heading` (a [`heading_body`]) in `frame`, with the attention count for
/// `waiting` panes, if any: on its own column, or under the name.
pub(super) fn with_count(frame: El, heading: El, waiting: usize, p: &Look) -> El {
    let count = (waiting > 0).then(|| attention_count(waiting, p));
    if count_under(p) {
        frame.child(heading.children(count))
    } else {
        frame.child(heading).children(count)
    }
}

/// A heading's name over its optional one-line summary in quiet ink; the
/// summary wraps, never cut, at the largest text sizes (audit row 25).
pub(super) fn heading_body(title: El, summary: Option<String>, p: &Look) -> El {
    col()
        .grow(1.0)
        .min_w(0.0)
        .gap(p.space.s0_5)
        .child(title)
        .children(summary.filter(|s| !s.is_empty()).map(|summary| {
            text(summary)
                .font(p.phone.caption)
                .color(p.roles.text.dim.paint())
                .wrap()
                .a11y_hidden()
        }))
}

/// A trailing disclosure on the same grid as the pane selection check.
pub(super) fn chevron(points_right: bool, p: &Look) -> El {
    let mark = crate::ui::rows::disclosure(points_right, grid::trail_mark(p), p);
    grid::trail_slot(Some(mark), grid::trail_w(p), p)
}

/// Attention is a mark and number, not another surface. The header names
/// it. The chrome's one count (`state_marks::attention_count`) at the
/// phone's type, a touch row's glyph tall so headings line up.
pub(super) fn attention_count(count: usize, p: &Look) -> El {
    crate::ui::state_marks::attention_count(count, &p.phone, p)
        .min_h(p.icon.size.lg + p.space.s1)
        .a11y_hidden()
}

/// The Needs you band's heading, set as every section heading is: its
/// name, the count as the sessions' headings mark attention, and the
/// disclosure on their column, here to the Inbox, where every question
/// can be answered in place. A touch row tall, as theirs are, and a tap
/// anywhere on it opens the Inbox. To assistive technology it stays a
/// heading, so the rotor finds the band, and the disclosure is its own
/// "Open Inbox" button. At the accessibility sizes the name takes the
/// whole measure, with the count and the disclosure under it.
pub(super) fn inbox_heading(key: &str, title: &str, count: usize, label: String, p: &Look) -> El {
    let open = |d: &mut Desk, tx: &mut rune::Tx| d.phone_action(crate::keys::Shortcut::Inbox, tx);
    // The disclosure is the touch row's height, so the row adds no padding.
    let frame = heading_row(row().key(key.to_owned()), p)
        .py(0.0)
        .role("heading")
        .label(label)
        .on_press_tx(open);
    let name = heading_body(
        heading_title(title.to_owned(), p).key(format!("{key}-title")),
        None,
        p,
    );
    let count = (count > 0).then(|| attention_count(count, p));
    let disclosure = control(&format!("{key}-open"), "Open Inbox", p, open)
        .px(0.0)
        .w(grid::trail_w(p))
        .center()
        .child(crate::ui::rows::disclosure(true, grid::trail_mark(p), p));
    if !count_under(p) {
        return frame.child(name).children(count).child(disclosure);
    }
    frame.child(
        name.child(
            row()
                .gap(p.space.s1)
                .items_center()
                .children(count)
                .child(disclosure),
        ),
    )
}
