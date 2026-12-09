use std::sync::Arc;

use phux_client_core::grid::{CELL_BOLD, COLOR_KIND_PALETTE, COLOR_KIND_RGB};
use phux_client_runtime::control::SessionDescriptor;
use phux_client_runtime::publication::FrameColors;
use phux_protocol::ids::ResourceId;

use super::screen::{colors, screen_frame};
use super::{KEPT, Preview, PreviewKey, Previews, typed_spaces};

fn theme() -> phux_client_runtime::engine::TerminalTheme {
    phux_client_runtime::engine::TerminalTheme {
        ansi16: [[10, 20, 30]; 16],
        extended: false,
        foreground: [200, 200, 200],
        background: [1, 2, 3],
        cursor: [255, 255, 255],
    }
}

fn read(json: &serde_json::Value) -> Arc<phux_client_runtime::publication::GridFrame> {
    screen_frame(
        &json.to_string(),
        ResourceId::local(4),
        colors(None, &theme()),
    )
    .expect("a screen")
}

fn session(id: u32, name: &str) -> SessionDescriptor {
    SessionDescriptor {
        id,
        name: name.into(),
        attached_client_count: 0,
        keep_empty: false,
        created_at_unix_secs: 0,
        key: None,
        touched: None,
        lifetime: None,
        revision: None,
        members: 0,
        arrangement: None,
        awaiting_organization: false,
        project: None,
        project_link: None,
    }
}

#[test]
fn a_read_screen_keeps_its_words_colours_and_cursor() {
    let frame = read(&serde_json::json!({
        "cols": 10, "rows": 3,
        "cursor": { "x": 2, "y": 1, "visible": true },
        "lines": ["ok 漢", "$ ", ""],
        "cells": [
            { "col": 0, "row": 0, "style": {
                "bold": true, "fg": { "kind": "palette", "index": 2 },
                "bg": { "kind": "rgb", "r": 9, "g": 8, "b": 7 } } }
        ]
    }));
    assert_eq!((frame.cols, frame.rows), (10, 3));
    assert_eq!(frame.row_text(0), "ok 漢");
    assert_eq!(frame.row_text(1), "$");
    assert!(frame.cursor.visible);
    assert_eq!((frame.cursor.col, frame.cursor.row), (2, 1));
    let cell = frame.cell(0, 0).unwrap();
    assert_ne!(cell.flags & CELL_BOLD, 0);
    let meta = frame.buffer.metadata[0];
    assert_eq!(meta.foreground_kind, COLOR_KIND_PALETTE);
    assert_eq!(meta.foreground_palette_index, 2);
    assert_eq!(meta.background_kind, COLOR_KIND_RGB);
    assert_eq!(
        [cell.background_r, cell.background_g, cell.background_b],
        [9, 8, 7]
    );
    // The wide character takes two cells, its tail a spacer.
    assert_eq!(frame.cell(0, 3).unwrap().wide, 1);
    assert_eq!(frame.cell(0, 4).unwrap().wide, 2);
    // Against the theme's ground, not one of its own.
    assert!(!frame.colors.has_background);
    assert_eq!(frame.colors.background.b, 3);
    // Anchored on the cursor's row: nothing worth showing below it.
    assert_eq!(Preview::new(frame).anchor, 1);
}

#[test]
fn a_screen_that_is_not_one_reads_as_nothing() {
    let colors = FrameColors::default();
    assert!(screen_frame("{\"lines\": 3}", ResourceId::local(1), colors).is_none());
}

#[test]
fn the_same_screen_read_twice_keeps_the_first_picture() {
    let json = serde_json::json!({ "cols": 4, "rows": 1, "lines": ["hi"] });
    let key = PreviewKey::of(1, &session(1, "work"));
    let mut previews = Previews::default();
    let first = read(&json);
    previews.put(key.clone(), Preview::new(Arc::clone(&first)));
    previews.put(key.clone(), Preview::new(read(&json)));
    let kept = previews.get(&key).unwrap();
    assert!(Arc::ptr_eq(&kept.frame, &first), "nothing to redraw");
    let changed = read(&serde_json::json!({ "cols": 4, "rows": 1, "lines": ["bye"] }));
    previews.put(key.clone(), Preview::new(Arc::clone(&changed)));
    assert!(Arc::ptr_eq(&previews.get(&key).unwrap().frame, &changed));
}

#[test]
fn only_the_most_recent_sessions_are_kept() {
    let mut previews = Previews::default();
    let frame = read(&serde_json::json!({ "cols": 4, "rows": 1, "lines": ["x"] }));
    let key = |n: u32| PreviewKey::of(1, &session(n, &format!("s{n}")));
    for n in 0..=u32::try_from(KEPT).unwrap() {
        previews.put(key(n), Preview::new(Arc::clone(&frame)));
        if n == 1 {
            // Chosen again: the most recent, so the first to go is 0.
            previews.touch(&key(0));
        }
    }
    assert_eq!(previews.len(), KEPT);
    assert!(previews.get(&key(0)).is_some());
    assert!(previews.get(&key(1)).is_none(), "the least recent went");
    // Another server's session of the same name is another session.
    assert!(
        previews
            .get(&PreviewKey::of(2, &session(2, "s2")))
            .is_none()
    );
}

/// A live terminal keeps a typed space as one; the same screen read back
/// leaves the cell empty. Both are the same picture: the same revision,
/// anchored on the same row, so a return to a session left holds still.
#[test]
fn a_live_frame_and_its_read_back_are_the_same_picture() {
    let json = serde_json::json!({
        "cols": 12, "rows": 4,
        "cursor": { "x": 0, "y": 0, "visible": false },
        "lines": ["$ ls -la", "a  b", "", ""]
    });
    let live = Preview::new(typed_spaces(read(&json)));
    let back = Preview::new(read(&json));
    assert_eq!(live.frame.row_text(3), "", "a row of spaces says nothing");
    assert_eq!(live.revision, back.revision);
    assert_eq!(live.anchor, back.anchor);
    assert_eq!(back.anchor, 1, "the last row with words");
    let key = PreviewKey::of(1, &session(1, "work"));
    let mut previews = Previews::default();
    previews.put(key.clone(), live.clone());
    previews.put(key.clone(), back);
    assert!(Arc::ptr_eq(&previews.get(&key).unwrap().frame, &live.frame));
}
