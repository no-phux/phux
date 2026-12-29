//! The sessions of a computer over protocol 2, on the same page and grid as
//! those of 1.x. The one on screen has its tabs and blocks under it.

use phux_client::blocks::State as Link;
use phux_client_core::blocks::{Own, Row, SessionLine, SessionView, card, questions, rows, title};
use phux_core::SessionKey;
use phux_core::block::{Block, BlockKey, CloseTarget, TabKey};
use rune::{El, col, row, text};

use super::{Desk, Look, card as surface, control, grid, icons, note};
use crate::activity::Mark;
use crate::addressable::Identity;
use crate::desk::phone::server::Aside;
use crate::server::Server;
use crate::server::inbox::Waiting;
use crate::ui::phone::server::mark_of;
use crate::ui::tokens::{Paint, Voice};

mod changes;
mod linked;
pub(super) use changes::{footer, menu};
use changes::{holds, with_actions};

/// One line of the page.
struct Line {
    key: String,
    title: String,
    detail: String,
    mark: Mark,
    current: bool,
    /// None for a computer.
    identity: Option<Identity>,
}

/// Every session of the computer, and under them those of the computers that
/// it has linked.
pub(super) fn sessions(desk: &Desk, query: &[String], p: &Look) -> Option<El> {
    let server = desk.server()?;
    let lines = server.computer.records(|records| {
        let host = records.host()?;
        let lines = host.sessions().into_iter();
        let lines = lines.filter(|line| crate::server::is_listed(host, line));
        Some(lines.cloned().collect::<Vec<_>>())
    });
    let list = col()
        .key("phone-two-sessions")
        .w_full()
        .gap(grid::block_gap(p));
    let Some(lines) = lines else {
        let note = note(not_yet(server), p);
        return Some(list.children(linked::back(desk, p)).child(note));
    };
    let sections: Vec<_> = lines
        .iter()
        .filter_map(|line| section(desk, line, query, p))
        .chain(linked::list(server, query, p))
        .collect();
    if sections.is_empty() {
        let words = if query.is_empty() {
            "No sessions yet"
        } else {
            "No matches"
        };
        return Some(list.child(note(words, p)));
    }
    let waiting = query.is_empty().then(|| waiting(server, p)).flatten();
    let back = query.is_empty().then(|| linked::back(desk, p)).flatten();
    let list = list.children(back).children(waiting);
    Some(list.children(sections))
}

fn not_yet(server: &Server) -> String {
    let doing = format!("{} {}", server.looking(), server.name);
    match (server.computer.state(), server.why_away()) {
        (Link::Refused(why), _) => why,
        (_, Some(why)) => format!("{doing}. {why}"),
        _ => format!("{doing}…"),
    }
}

/// A tap on a block: go there, and close the page.
fn opens(session: SessionKey, block: BlockKey) -> impl Fn(&mut Desk) + Clone + 'static {
    move |d: &mut Desk| {
        d.open_block_of_server(session, block);
        d.close_phone_sessions_picked();
    }
}

/// What waits for the person, before everything else.
fn waiting(server: &Server, p: &Look) -> Option<El> {
    let waits = crate::server::inbox::waiting(&server.computer).into_iter();
    let row = |one: Waiting| {
        let line = Line {
            key: format!("phone-two-waits-{}", one.block),
            identity: server.computer.records(|records| {
                let view = records.session(one.session)?;
                let row = rows(view).into_iter().find(|row| row.block == one.block)?;
                Some(identity(view, &row))
            }),
            detail: needs_you(one.ask.as_ref().map_or("", |ask| &ask.title)),
            title: one.who,
            mark: Mark::Blocked,
            current: false,
        };
        Some(line_row(&line, p, opens(one.session, one.block)))
    };
    let rows: Vec<_> = waits.filter_map(row).collect();
    (!rows.is_empty()).then(|| surface(rows, p).key("phone-two-waiting"))
}

fn needs_you(ask: &str) -> String {
    let words = Mark::Blocked.word();
    if ask.is_empty() {
        return words.to_owned();
    }
    format!("{words} · {ask}")
}

/// One session: its own line, and what is in it when that was read and it is
/// on screen, or when something in it is searched for.
fn section(desk: &Desk, line: &SessionLine, query: &[String], p: &Look) -> Option<El> {
    let server = desk.server()?;
    let key = line.session.key;
    let current = server.session() == Some(key);
    let nothing = Own::new(None);
    let own = if current { server.own() } else { &nothing };
    let blocks = server.computer.records(|records| {
        let view = records.session(key)?;
        Some(block_lines(view, own))
    });
    let name = &line.session.name;
    let matched = super::inventory::matches(query, &[name]);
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
    let mut lines = vec![head(desk, line, current, p)];
    let names: Vec<_> = blocks
        .iter()
        .map(|(_, line, _)| line.title.clone())
        .collect();
    let mut tab_before = None;
    for (at, line, tab) in blocks {
        // A tab that is called like what is in it is named once.
        let heads = tab_before != Some(at.tab) && !names.contains(&tab);
        tab_before = Some(at.tab);
        let row = line_row(&line, p, opens(key, at.block));
        let row = holds(row, &line.key, key, CloseTarget::Block(at.block));
        let heading = heads.then(|| tab_line(&tab, at.tab, p));
        lines.push(col().w_full().children(heading).child(row));
    }
    Some(surface(lines, p).key(format!("phone-two-session-{key}")))
}

fn head(desk: &Desk, line: &SessionLine, current: bool, p: &Look) -> El {
    let key = line.session.key;
    let head = session_line(
        format!("phone-two-session-head-{key}"),
        line.session.name.clone(),
        (line.blocks, line.needs_you, line.unseen),
    );
    let row = line_row(&head, p, move |d: &mut Desk| d.open_session_of_server(key));
    with_actions(desk, row, line, current, p)
}

/// A session, with how many blocks it has, how many of them wait for
/// somebody, and how many have something new.
fn session_line(key: String, title: String, (blocks, needs_you, unseen): (u32, u32, u32)) -> Line {
    Line {
        key,
        title,
        detail: phux_design::plural("count.panes", blocks.into()).unwrap_or_default(),
        mark: match (needs_you, unseen) {
            (0, 0) => Mark::None,
            (0, _) => Mark::Done,
            _ => Mark::Blocked,
        },
        current: false,
        identity: Some(Identity::kind(
            phux_protocol::ids::ResourceKind::AgentSession,
        )),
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
    let asks = questions(view);
    rows(view)
        .into_iter()
        .map(|row| {
            let card = card(view, row.block);
            let ask = asks.iter().find(|one| one.block == row.block);
            let ask = ask.map(|one| one.ask.title.as_str());
            let ask = ask.or_else(|| row.needs_you.then_some(""));
            let tab = row.tab.map(|tab| own.tab_title(view, tab));
            let line = Line {
                key: format!("phone-two-block-row-{}", row.block),
                title: title(view, row.block),
                detail: with_silence(detail(&card, ask), view.block(row.block)),
                mark: mark_of(&card.state, row.needs_you, row.finished_unseen),
                current: shown == Some(row.block),
                identity: Some(identity(view, &row)),
            };
            (row, line, tab.unwrap_or_else(|| "In no tab".to_owned()))
        })
        .collect()
}

/// How it is, in one line: first what it wants of the person.
fn detail(card: &phux_client_core::blocks::Card, ask: Option<&str>) -> String {
    if let Some(ask) = ask {
        return needs_you(ask);
    }
    let words = card.state.words();
    match &card.note {
        Some(note) if !note.is_empty() => format!("{words} · {note}"),
        _ => words,
    }
}

/// Where somebody silenced it, that is said, so that nobody wonders. It is
/// first, for a long question is cut.
fn with_silence(detail: String, block: Option<&Block>) -> String {
    match block {
        Some(block) if !block.is_counted() => format!("Muted · {detail}"),
        Some(block) if !block.is_told() => format!("Unread only · {detail}"),
        _ => detail,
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

fn line_row(line: &Line, p: &Look, press: impl Fn(&mut Desk) + Clone + 'static) -> El {
    let s = &p.space;
    let font = if line.current {
        p.phone.body.semibold()
    } else {
        p.phone.body
    };
    // The Inbox has the whole question. At the largest sizes two lines hold
    // next to none of it.
    let most = if p.large_text() { 6 } else { 2 };
    let height = p.phone.body.line_px();
    let size = grid::glyph(p);
    let mark = line.identity.as_ref().map_or_else(
        || rune::icon(&icons::MACHINES, size).color(p.roles.text.dim.paint()),
        |identity| crate::ui::tile::mark(identity, line.mark, grid::card_fill(p), size, p),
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
                .max_lines(most)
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
    let on = desk.phone.server()?;
    let (label, detail) = match (on.aside, on.server.computer.state()) {
        // There is no newer one just now.
        (Some(_), Link::Old) => return None,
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
    pub(crate) fn open_session_of_server(&mut self, session: SessionKey) {
        let turn = self
            .phone
            .server_mut()
            .map(|on| on.server.pick_session(session));
        self.took_turn(turn.unwrap_or_default());
    }

    /// Go to a block of the computer on screen.
    pub(crate) fn open_block_of_server(
        &mut self,
        session: SessionKey,
        block: phux_core::block::BlockKey,
    ) {
        let on = self.phone.server_mut();
        let turn = on.map(|on| on.server.show_block(session, block));
        self.took_turn(turn.unwrap_or_default());
    }
}

/// What a block of the computer on screen is, how it is, and whether it is
/// on the screen, for a list elsewhere.
pub(in crate::ui) fn face_of(
    desk: &Desk,
    session: SessionKey,
    block: BlockKey,
) -> Option<(Identity, Mark, bool)> {
    let server = desk.server()?;
    let is_shown = server.pane.as_ref().is_some_and(|pane| pane.block == block);
    server.computer.records(|records| {
        let view = records.session(session)?;
        let row = rows(view).into_iter().find(|row| row.block == block)?;
        let state = card(view, block).state;
        let mark = mark_of(&state, row.needs_you, row.finished_unseen);
        Some((identity(view, &row), mark, is_shown))
    })
}
