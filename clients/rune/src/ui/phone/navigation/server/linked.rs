//! The computers that the paired one has linked, on its Sessions page, and
//! the way back from one of them.

use phux_core::SessionKey;
use phux_protocol::v2::host::Computer;
use rune::El;

use super::super::{Desk, Look, card as surface};
use super::{Line, line_row, session_line};
use crate::activity::Mark;
use crate::server::Server;
use crate::ui::phone::navigation::inventory::matches;

/// Each of them, with its sessions that have something in them.
pub(super) fn list(server: &Server, query: &[String], p: &Look) -> Vec<El> {
    let linked = server.linked.list().iter();
    linked.filter_map(|one| card(one, query, p)).collect()
}

fn card(computer: &Computer, query: &[String], p: &Look) -> Option<El> {
    let name = &computer.name;
    let sessions: Vec<_> = sessions(computer)
        .into_iter()
        .filter(|(_, line)| matches(query, &[name, &line.title]))
        .collect();
    if sessions.is_empty() && !matches(query, &[name]) {
        return None;
    }
    let count = u64::try_from(sessions.len()).unwrap_or_default();
    let count = || phux_design::plural("count.sessions", count).unwrap_or_default();
    let head = host_line(
        format!("phone-two-linked-{name}"),
        name.clone(),
        computer.why.clone().unwrap_or_else(count),
    );
    let mut rows = vec![line_row(&head, p, opens(name, None))];
    let sessions = sessions.iter();
    rows.extend(sessions.map(|(key, line)| line_row(line, p, opens(name, Some(*key)))));
    Some(surface(rows, p).key(format!("phone-two-linked-card-{name}")))
}

/// None of one that is away.
fn sessions(computer: &Computer) -> Vec<(SessionKey, Line)> {
    let Some(view) = &computer.view else {
        return Vec::new();
    };
    let full = view.sessions.iter().filter(|line| line.blocks > 0);
    full.map(|line| {
        let key = SessionKey::from_bytes(*line.session.key.as_bytes());
        let row = session_line(
            format!("phone-two-linked-{}-{key}", computer.name),
            line.session.name.clone(),
            (line.blocks, line.needs_you, line.unseen),
        );
        (key, row)
    })
    .collect()
}

const fn host_line(key: String, title: String, detail: String) -> Line {
    Line {
        key,
        title,
        detail,
        mark: Mark::None,
        current: false,
        identity: None,
    }
}

fn opens(name: &str, session: Option<SessionKey>) -> impl Fn(&mut Desk) + Clone + 'static {
    let name = name.to_owned();
    move |desk| {
        desk.close_phone_navigation();
        desk.open_linked(&name, session);
    }
}

/// The way back to the paired computer, and how many wait there.
pub(super) fn back(desk: &Desk, p: &Look) -> Option<El> {
    let paired = desk.paired_server().filter(|_| desk.shows_linked())?;
    let detail = match paired.needs_you() {
        0 => "The computer that this phone is paired with".to_owned(),
        1 => "1 needs you there".to_owned(),
        many => format!("{many} need you there"),
    };
    let title = format!("Back to {}", paired.name);
    let line = host_line("phone-two-back".to_owned(), title, detail);
    let row = line_row(&line, p, |desk: &mut Desk| {
        desk.close_phone_navigation();
        desk.back_to_paired();
    });
    Some(surface([row], p).key("phone-two-back-card"))
}
