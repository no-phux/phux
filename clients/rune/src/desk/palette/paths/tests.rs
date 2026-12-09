//! The path picker while the host answers: rows kept, a late note.

use phux_client_runtime::control::{PathAnswer, PathMatch, PathMatchKind};
use phux_protocol::ids::ResourceId;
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
