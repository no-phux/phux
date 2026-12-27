//! The path picker while the host answers: rows kept, a late note, and
//! Return held for the answer.

use std::sync::Arc;

use phux_client_runtime::Client;
use phux_client_runtime::control::{PathAnswer, PathMatch, PathMatchKind};
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::FrameKind;
use rune::{Env, Runtime};

use super::{PathSearch, SHOW_AFTER};
use crate::desk::Desk;
use crate::palette::Mode;

fn answer(request_id: u32, paths: &[&str]) -> PathAnswer {
    PathAnswer {
        request_id,
        root: "/work".to_owned(),
        parent: None,
        rows: (paths.iter())
            .map(|path| PathMatch {
                path: (*path).to_owned(),
                kind: PathMatchKind::File,
            })
            .collect(),
        status: None,
        failure: None,
        message: String::new(),
    }
}

/// The path picker open over `rows`, a query pending as `pending`.
fn picker(rows: &[&str], pending: u32) -> Runtime<Desk> {
    let mut desk = crate::test_support::window();
    desk.open_palette(Mode::Paths);
    desk.connection.paths = Some(PathSearch {
        terminal: ResourceId::local(1),
        origin: "/work".to_owned(),
        pending,
        asked: None,
        slow: false,
        return_held: false,
        rows: rows.iter().map(|p| ((*p).to_owned(), false)).collect(),
        note: None,
    });
    let mut rt =
        crate::test_support::runtime(desk, crate::ui::view, (1100.0, 720.0), Env::new(true, 2.0));
    rt.frame(0.0);
    rt
}

fn says_searching(rt: &Runtime<Desk>) -> bool {
    (rt.elements().iter()).any(|e| e.text.as_deref() == Some("Searching…"))
}

/// A key typed into the path picker keeps the last answer's rows, and the
/// pick on them, until the host answers: the panel never empties.
#[test]
fn a_pending_query_keeps_the_rows_and_the_pick_until_its_answer() {
    let mut rt = picker(&["/work/a.rs", "/work/b.rs", "/work/c.rs"], 0);
    rt.update(|d, _| d.palette_picked = 2);
    rt.frame(0.0);
    let height = crate::ui::element(&rt, "palette").rect[3];
    rt.update(|d, _| {
        d.palette_query.replace_text("b");
        d.palette_edited();
        // No server here: the query is in flight as a live one would be.
        let search = d.connection.paths.as_mut().unwrap();
        search.pending = 7;
        search.note = None;
    });
    rt.frame(0.0);
    assert!(rt.find("palette-row-2").is_some(), "the rows stay");
    assert_eq!(rt.state.palette_picked, 2, "and so does the pick");
    assert_eq!(crate::ui::element(&rt, "palette").rect[3], height);
    assert!(!says_searching(&rt));
    rt.update(|d, _| d.install_path_answer(answer(7, &["/work/b.rs"])));
    rt.frame(0.0);
    assert!(
        rt.find("palette-row-1").is_none(),
        "the answer replaces them"
    );
    assert_eq!(rt.state.palette_picked, 0);
}

/// With nothing to show, "Searching…" waits out a fast answer: only a host
/// quiet past `SHOW_AFTER` gets it.
#[test]
fn searching_is_said_only_after_a_quiet_wait_with_no_rows() {
    let mut rt = picker(&[], 3);
    rt.update(|d, tx| {
        d.clock = 1.0;
        assert!(!d.wait_for_paths(tx), "the wait starts");
    });
    rt.frame(0.0);
    assert!(!says_searching(&rt), "a fast answer never flashes it");
    rt.update(|d, tx| {
        d.clock = 1.0 + SHOW_AFTER / 2.0;
        assert!(!d.wait_for_paths(tx));
    });
    rt.update(|d, tx| {
        d.clock = 1.0 + SHOW_AFTER;
        assert!(d.wait_for_paths(tx), "the wait ran out: redraw");
        assert!(!d.wait_for_paths(tx), "once");
    });
    rt.frame(0.0);
    assert!(says_searching(&rt));
    rt.update(|d, _| d.install_path_answer(answer(3, &["/work/a.rs"])));
    rt.frame(0.0);
    assert!(!says_searching(&rt));
    assert!(rt.find("palette-row-0").is_some());
}

/// A live window's path picker over `rows`, a query pending as `pending`,
/// and its client, drained.
fn live_picker(rows: &[(&str, bool)], pending: u32) -> (Arc<Client>, Runtime<Desk>) {
    use crate::test_support::server::{pane, session};
    let (client, mut rt) = crate::test_support::input_fixture();
    let terminal = (rt.state.connection.shown.as_ref())
        .unwrap()
        .resource
        .clone();
    let here = session(1, "work", 1);
    let mut panes = vec![pane(1, &here, "shell", Some("/work"))];
    panes[0].terminal_id = terminal.clone();
    let topology = crate::desk::topology(vec![here], panes);
    let rows: Vec<_> = (rows.iter())
        .map(|(p, dir)| ((*p).to_owned(), *dir))
        .collect();
    rt.update(move |d, _| {
        d.connection.topology = Some(topology);
        d.open_palette(Mode::Paths);
        d.connection.paths = Some(PathSearch {
            terminal,
            origin: "/work".to_owned(),
            pending,
            asked: None,
            slow: false,
            return_held: false,
            rows,
            note: None,
        });
    });
    let _ = crate::test_support::sent(&client);
    (client, rt)
}

/// What the window pasted, as text.
fn pasted(client: &Client) -> Vec<String> {
    use phux_protocol::input::InputEvent;
    use phux_protocol::wire::frame::Command;
    let events = (crate::test_support::sent(client).into_iter()).flat_map(|frame| match frame {
        FrameKind::InputPaste { event, .. } => vec![InputEvent::Paste(event)],
        FrameKind::Command {
            command: Command::ApplyInput { events, .. },
            ..
        } => events,
        _ => Vec::new(),
    });
    events
        .filter_map(|event| match event {
            InputEvent::Paste(paste) => Some(String::from_utf8_lossy(&paste.data).into_owned()),
            _ => None,
        })
        .collect()
}

/// Return over the last query's rows waits for the new query's answer and
/// inserts its first row: never a path the old listing left on screen.
#[test]
fn return_while_a_query_is_pending_takes_its_answers_first_row() {
    let (client, mut rt) = live_picker(&[("/work/.git", true)], 7);
    rt.update(|d, _| d.palette_query.replace_text("Cargo.toml"));
    rt.update(|d, tx| d.palette_run(None, tx));
    assert!(
        pasted(&client).is_empty(),
        "nothing goes in before the answer"
    );
    assert!(rt.state.palette_open, "the picker waits for it");
    rt.update(|d, tx| d.answer_paths(answer(7, &["/work/Cargo.toml"]), tx));
    assert_eq!(pasted(&client), ["Cargo.toml"]);
    assert!(!rt.state.palette_open);
}

#[test]
fn return_never_inserts_a_path_beyond_the_drawn_list() {
    use crate::palette::ROWS;
    let mut paths = [("/work/other", false); ROWS + 1];
    paths[ROWS - 1].0 = "/work/visible";
    paths[ROWS].0 = "/work/hidden";
    let (client, mut rt) = live_picker(&paths, 0);
    rt.update(|d, _| {
        d.palette_query.replace_text("den");
        d.palette_picked = ROWS;
    });
    rt.frame(0.0);
    let key = crate::ui::element_keys::palette_row(ROWS - 1);
    assert!(crate::ui::element(&rt, &key).item_selected);
    rt.update(|d, tx| d.palette_run(None, tx));
    assert_eq!(pasted(&client), ["visible"]);
}

/// Return with no query pending runs the picked row straight away.
#[test]
fn return_over_an_answered_query_runs_at_once() {
    let (client, mut rt) = live_picker(&[("/work/a.rs", false)], 0);
    rt.update(|d, _| d.palette_query.replace_text("a.rs"));
    rt.update(|d, tx| d.palette_run(None, tx));
    assert_eq!(pasted(&client), ["a.rs"]);
}
