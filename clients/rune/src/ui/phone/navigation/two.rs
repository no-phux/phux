//! The sessions of a computer over protocol 2, on the same page and grid as
//! those of 1.x. The one on screen has its tabs and blocks under it.

use phux_client::blocks::State as Link;
use phux_client_core::blocks::{Own, Row, SessionLine, SessionView, card, rows, title};
use phux_core::SessionKey;
use phux_core::block::TabKey;
use rune::{El, col, row, text};

use super::{Desk, Look, card as surface, control, grid, icons, note};
use crate::activity::Mark;
use crate::addressable::Identity;
use crate::desk::phone::two::Aside;
use crate::ui::phone::two::mark_of;
use crate::ui::tokens::{Paint, Voice};

/// One line of the page.
struct Line {
    key: String,
    title: String,
    detail: String,
    mark: Mark,
    current: bool,
    identity: Identity,
}

/// Every session of the computer. Those of others it is linked to are named
/// too, and opened where they are.
pub(super) fn sessions(desk: &Desk, query: &[String], p: &Look) -> Option<El> {
    let two = desk.two()?;
    let lines = two.computer.records(|records| {
        let host = records.host()?;
        let named = |line: &SessionLine| {
            let far = !crate::two::is_here(host, line);
            let far = far.then(|| host.hosts().find(|other| other.host == line.host));
            (line.clone(), far.flatten().map(|host| host.name.clone()))
        };
        Some(host.sessions().into_iter().map(named).collect::<Vec<_>>())
    });
    let list = col()
        .key("phone-two-sessions")
        .w_full()
        .gap(grid::block_gap(p));
    let Some(lines) = lines else {
        return Some(list.child(note(not_yet(&two.computer.state(), &two.name), p)));
    };
    let sections: Vec<_> = lines
        .iter()
        .filter_map(|(line, far)| section(desk, line, far.as_deref(), query, p))
        .collect();
    if sections.is_empty() {
        let words = if query.is_empty() {
            "No sessions yet"
        } else {
            "No matches"
        };
        return Some(list.child(note(words, p)));
    }
    Some(list.children(sections))
}

fn not_yet(state: &Link, name: &str) -> String {
    match state {
        Link::Refused(why) => why.clone(),
        Link::Looking { why: Some(why) } => format!("Looking for {name}. {why}"),
        _ => format!("Looking for {name}…"),
    }
}

/// One session: its own line, and what is in it when that was read and it is
/// on screen, or when something in it is searched for.
fn section(
    desk: &Desk,
    line: &SessionLine,
    far: Option<&str>,
    query: &[String],
    p: &Look,
) -> Option<El> {
    let two = desk.two()?;
    let key = line.session.key;
    let current = far.is_none() && two.session() == Some(key);
    let nothing = Own::new(None);
    let own = if current { two.own() } else { &nothing };
    let blocks = two.computer.records(|records| {
        let view = records.session(key).filter(|_| far.is_none())?;
        Some(block_lines(view, own))
    });
    let name = &line.session.name;
    let matched = super::inventory::matches(query, &[name, far.unwrap_or_default()]);
    let blocks: Vec<_> = blocks
        .unwrap_or_default()
        .into_iter()
        .filter(|(_, line, tab)| {
            let found = super::inventory::matches(query, &[name, &line.title, &line.detail, tab]);
            if query.is_empty() { current } else { found }
        })
        .collect();
    if !matched && blocks.is_empty() {
        return None;
    }
    let mut lines = vec![head(line, far, current, p)];
    let mut tab_before = None;
    let several = blocks.iter().any(|(at, ..)| at.tab != blocks[0].0.tab);
    for (at, line, tab) in blocks {
        if several && tab_before != Some(at.tab) {
            tab_before = Some(at.tab);
            lines.push(tab_line(&tab, at.tab, p));
        }
        let block = at.block;
        lines.push(line_row(line, p, move |d: &mut Desk| {
            d.open_block_of_two(key, block);
            d.close_phone_sessions_picked();
        }));
    }
    Some(surface(lines, p).key(format!("phone-two-session-{key}")))
}

fn head(line: &SessionLine, far: Option<&str>, current: bool, p: &Look) -> El {
    let count = u64::from(line.blocks);
    let count = phux_design::plural("count.panes", count).unwrap_or_default();
    let detail = match far {
        Some(far) => format!("on {far}: open it there"),
        None => count,
    };
    let mark = match (line.needs_you, line.unseen) {
        (0, 0) => Mark::None,
        (0, _) => Mark::Done,
        _ => Mark::Blocked,
    };
    let key = line.session.key;
    let head = Line {
        key: format!("phone-two-session-head-{key}"),
        title: line.session.name.clone(),
        detail,
        mark,
        current: false,
        identity: Identity {
            glyph: None,
            ..Identity::kind(phux_protocol::ids::ResourceKind::AgentSession)
        },
    };
    let row = line_row(head, p, move |d: &mut Desk| d.open_session_of_two(key));
    if far.is_some() || current {
        row.disabled(far.is_some())
    } else {
        row
    }
}

fn tab_line(name: &str, tab: Option<TabKey>, p: &Look) -> El {
    let tab = tab.map_or_else(|| "none".to_owned(), |tab| tab.to_string());
    row()
        .key(format!("phone-two-tab-heading-{tab}"))
        .w_full()
        .px(grid::inset(p))
        .pt(p.space.s2)
        .role("heading")
        .label(name.to_owned())
        .child(
            text(name.to_owned())
                .font(p.phone.caption.semibold())
                .color(p.roles.text.dim.paint())
                .truncate()
                .a11y_hidden(),
        )
}

/// What a session holds, each with the name of its tab.
fn block_lines(view: &SessionView, own: &Own) -> Vec<(Row, Line, String)> {
    let shown = own.focused(view);
    rows(view)
        .into_iter()
        .map(|row| {
            let card = card(view, row.block);
            let tab = row.tab.map(|tab| own.tab_title(view, tab));
            let line = Line {
                key: format!("phone-two-block-row-{}", row.block),
                title: title(view, row.block),
                detail: detail(&card),
                mark: mark_of(&card.state, row.needs_you, row.finished_unseen),
                current: shown == Some(row.block),
                identity: identity(view, &row),
            };
            (row, line, tab.unwrap_or_else(|| "In no tab".to_owned()))
        })
        .collect()
}

fn detail(card: &phux_client_core::blocks::Card) -> String {
    let words = card.state.words();
    match &card.note {
        Some(note) => format!("{words} · {note}"),
        None => words,
    }
}

/// The picture of who made it, where this app has one.
fn identity(view: &SessionView, row: &Row) -> Identity {
    let made_by = view.block(row.block).map(|block| &block.made_by);
    let creator = made_by.map(|made_by| made_by.creator.to_string());
    let creator = creator.unwrap_or_default();
    let kind = if creator == phux_protocol::v2::terminal::CREATOR {
        phux_protocol::ids::ResourceKind::Terminal
    } else {
        phux_protocol::ids::ResourceKind::AgentSession
    };
    let tool = creator.rsplit('.').next().map(str::to_owned);
    Identity {
        tool: tool.filter(|_| row.converses),
        agent: row.converses,
        ..Identity::kind(kind)
    }
}

fn line_row(line: Line, p: &Look, press: impl Fn(&mut Desk) + Clone + 'static) -> El {
    let s = &p.space;
    let font = if line.current {
        p.phone.body.semibold()
    } else {
        p.phone.body
    };
    let height = p.phone.body.line_px();
    let mark = crate::ui::tile::mark(
        &line.identity,
        line.mark,
        grid::card_fill(p),
        grid::glyph(p),
        p,
    );
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(s.s0_5)
        .child(
            text(line.title.clone())
                .font(font)
                .color(p.roles.text.text.paint())
                .wrap_anywhere()
                .max_lines(2)
                .a11y_hidden(),
        )
        .child(
            text(line.detail.clone())
                .font(p.phone.caption)
                .color(p.roles.text.dim.paint())
                .wrap()
                .a11y_hidden(),
        );
    let check = line.current.then(|| {
        rune::icon(&icons::CHECK, grid::trail_mark(p)).color(p.roles.accent.accent_text.paint())
    });
    let label = [&line.title, &line.detail]
        .into_iter()
        .filter(|words| !words.is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join(" · ");
    control(&line.key, &label, p, move |d, _| press(d))
        .w_full()
        .gap(s.s2)
        .px(grid::inset(p))
        .py(s.s2)
        .items_start()
        .focus_selected(line.current)
        .child(grid::lead_slot(mark, height, p))
        .child(words)
        .child(grid::trail_slot(check, height, p))
}

/// Where both servers run, the way to the other one.
pub(super) fn other_version(desk: &Desk, p: &Look) -> Option<El> {
    let on = desk.two.as_ref()?;
    let (label, detail) = match (on.aside, on.two.computer.state()) {
        (Some(Aside::Chosen), _) => ("Back to phux 2", "The newer server on this computer"),
        (None, Link::Here(welcome)) if welcome.old_too => (
            "Older sessions",
            "What still runs in phux 1 on this computer",
        ),
        _ => return None,
    };
    let is_back = on.aside.is_some();
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(p.space.s0_5)
        .child(
            text(label)
                .font(p.phone.body)
                .color(p.roles.text.text.paint())
                .wrap()
                .a11y_hidden(),
        )
        .child(
            text(detail)
                .font(p.phone.caption)
                .color(p.roles.text.dim.paint())
                .wrap()
                .a11y_hidden(),
        );
    let row = control(
        "phone-other-version",
        &format!("{label}. {detail}"),
        p,
        move |d: &mut Desk, _| {
            if is_back {
                d.show_new();
            } else {
                d.show_old(Aside::Chosen);
            }
        },
    )
    .w_full()
    .px(grid::inset(p))
    .py(p.space.s2)
    .child(words);
    Some(surface([row], p).key("phone-other-version-card"))
}

impl Desk {
    /// Go to a session of the computer on screen, with the page still open:
    /// what is in it comes under its name.
    fn open_session_of_two(&mut self, session: SessionKey) {
        if let Some(on) = &mut self.two {
            on.two.show_session(session);
        }
        let turn = self.two.as_mut().map(|on| on.two.settled());
        self.took_turn(turn.unwrap_or_default());
    }

    /// Go to a block of the computer on screen.
    pub(crate) fn open_block_of_two(
        &mut self,
        session: SessionKey,
        block: phux_core::block::BlockKey,
    ) {
        let turn = self
            .two
            .as_mut()
            .map(|on| on.two.show_block(session, block));
        self.took_turn(turn.unwrap_or_default());
    }
}
