use super::*;

use crate::render::overlay::RenderOverlay as _;

fn press(overlay: &mut CopyModeOverlay, key: PhysicalKey, mods: ModSet) -> OverlayCommand {
    overlay.handle_key(&crate::test_util::press_mods(key, mods))
}

fn plain(overlay: &mut CopyModeOverlay, key: PhysicalKey) -> OverlayCommand {
    press(overlay, key, ModSet::empty())
}

fn cells(row: &str) -> Vec<u32> {
    row.chars()
        .map(|c| if c == ' ' { 0 } else { u32::from(c) })
        .collect()
}

/// Press `keys` in turn and resolve the motion the last one asks for
/// against `rows`.
fn resolve(overlay: &mut CopyModeOverlay, keys: &[PhysicalKey], rows: &[&str]) {
    let mut asked = None;
    for &key in keys {
        asked = Some(plain(overlay, key));
    }
    let Some(OverlayCommand::Motion(req)) = asked else {
        panic!("{keys:?} asks for a motion, got {asked:?}");
    };
    let rows: Vec<Vec<u32>> = rows.iter().map(|row| cells(row)).collect();
    overlay.apply_copy_motion(req.motion, &rows);
}

/// From the middle of a word, `viw` selects the word and `vip` the
/// paragraph (a run of non-blank rows, selected as lines).
#[test]
fn text_objects_after_v_select_the_word_or_paragraph() {
    use PhysicalKey::{A, I, P, V, W};
    let rows = ["", "  foo bar baz", "next line", "", "after"];
    let mut overlay = CopyModeOverlay::new(1, 7, 20, 5);
    overlay.set_copy_viewport_top(100);
    // Without a selection, `i` is not a text object.
    assert_eq!(overlay.handle_vi_key(&crate::test_util::press(I)), None);

    resolve(&mut overlay, &[V, I, W], &rows);
    assert_eq!((overlay.anchor_row, overlay.anchor_col), (1, 6));
    assert_eq!((overlay.cursor_row, overlay.cursor_col), (1, 8));
    let OverlayCommand::Copy(req) = plain(&mut overlay, PhysicalKey::Y) else {
        panic!("y copies the word");
    };
    assert_eq!(
        req.mouse_anchor_screen,
        Some(ScreenSelectionPoint { col: 6, row: 101 })
    );
    assert_eq!((req.start_col, req.end_col), (6, 8));

    let mut overlay = CopyModeOverlay::new(1, 7, 20, 5);
    resolve(&mut overlay, &[V, A, W], &rows);
    assert_eq!((overlay.anchor_col, overlay.cursor_col), (6, 9));

    let mut overlay = CopyModeOverlay::new(1, 7, 20, 5);
    resolve(&mut overlay, &[V, I, P], &rows);
    assert_eq!(overlay.mode, SelectionMode::Line);
    assert_eq!((overlay.anchor_row, overlay.cursor_row), (1, 2));
    resolve(&mut overlay, &[A, P], &rows);
    assert_eq!((overlay.anchor_row, overlay.cursor_row), (1, 3));
}

#[test]
fn percent_jumps_between_matching_brackets_across_rows() {
    let rows = ["fn f(a) {", "  g(b)", "}"];
    let percent = crate::test_util::press_text(PhysicalKey::Digit5, Some("%"));
    let mut overlay = CopyModeOverlay::new(0, 7, 20, 3);
    let jump = |overlay: &mut CopyModeOverlay| {
        let OverlayCommand::Motion(req) = overlay.handle_key(&percent) else {
            panic!("% asks for a motion");
        };
        let rows: Vec<Vec<u32>> = rows.iter().map(|row| cells(row)).collect();
        overlay.apply_copy_motion(req.motion, &rows);
        (overlay.cursor_row, overlay.cursor_col)
    };
    assert_eq!(jump(&mut overlay), (2, 0));
    assert_eq!(jump(&mut overlay), (0, 8));
    overlay.place_cursor(1, 0, false);
    assert_eq!(jump(&mut overlay), (1, 5));
}

/// `C-y`/`C-e` scroll one line and the cursor rides along on its text,
/// unless the viewport could not move.
#[test]
fn ctrl_y_and_e_scroll_one_line_keeping_the_cursor_on_its_text() {
    let mut overlay = CopyModeOverlay::new(5, 3, 80, 24);
    overlay.set_copy_viewport_top(100);
    assert_eq!(
        press(&mut overlay, PhysicalKey::Y, ModSet::CTRL),
        OverlayCommand::ScrollViewport(-1)
    );
    overlay.set_copy_viewport_top(99);
    assert_eq!((overlay.cursor_row, overlay.cursor_col), (6, 3));
    assert_eq!(
        press(&mut overlay, PhysicalKey::E, ModSet::CTRL),
        OverlayCommand::ScrollViewport(1)
    );
    overlay.set_copy_viewport_top(100);
    assert_eq!(overlay.cursor_row, 5);
    // At the top of history nothing scrolls, so nothing moves.
    press(&mut overlay, PhysicalKey::Y, ModSet::CTRL);
    overlay.set_copy_viewport_top(100);
    assert_eq!(overlay.cursor_row, 5);
    // Other scrolls leave the cursor on its screen row.
    overlay.set_copy_viewport_top(90);
    assert_eq!(overlay.cursor_row, 5);
}

/// With `copy-mode-stay`, `y` copies, drops the selection, and copy
/// mode stays open.
#[test]
fn copy_mode_stay_keeps_copy_mode_open_after_y() {
    use crate::render::overlay::{OverlayOutcome, OverlayState};

    let mut overlay = CopyModeOverlay::new(2, 2, 80, 24);
    overlay.stay_after_yank = true;
    plain(&mut overlay, PhysicalKey::V);
    plain(&mut overlay, PhysicalKey::L);
    let mut stack = OverlayState::new();
    stack.push(Box::new(overlay));
    let OverlayOutcome::Copy(req) = stack.handle_key(&crate::test_util::press(PhysicalKey::Y))
    else {
        panic!("y copies");
    };
    assert_eq!((req.start_col, req.end_col), (2, 3));
    assert!(stack.is_active(), "copy mode stays open");
    let Some(selection) = stack.copy_selection() else {
        panic!("still in copy mode");
    };
    assert_eq!((selection.start_col, selection.end_col), (3, 3));
}

#[test]
fn hjkl_step_and_v_opens_a_selection_that_moves_extend() {
    let mut overlay = CopyModeOverlay::new(5, 5, 80, 24);
    plain(&mut overlay, PhysicalKey::H);
    plain(&mut overlay, PhysicalKey::K);
    assert_eq!((overlay.cursor_row, overlay.cursor_col), (4, 4));
    assert!(!overlay.has_selection(), "a plain step selects nothing");

    plain(&mut overlay, PhysicalKey::V);
    plain(&mut overlay, PhysicalKey::J);
    plain(&mut overlay, PhysicalKey::L);
    assert_eq!((overlay.anchor_row, overlay.anchor_col), (4, 4));
    assert_eq!((overlay.cursor_row, overlay.cursor_col), (5, 5));
    // A resolved word motion extends too.
    let mut rows = vec![Vec::new(); 5];
    rows.push(cells("aaaaaa   bbb"));
    overlay.apply_copy_motion(CopyMotion::Row(RowMotion::WordForward), &rows);
    assert_eq!((overlay.anchor_col, overlay.cursor_col), (4, 9));
    let OverlayCommand::Copy(req) = plain(&mut overlay, PhysicalKey::Y) else {
        panic!("y copies an open selection");
    };
    assert_eq!(req.grab, SelectionGrab::Rect);
    assert_eq!(
        (req.start_row, req.start_col, req.end_row, req.end_col),
        (4, 4, 5, 9)
    );

    // The same key again drops the selection; V and C-v pick the mode.
    plain(&mut overlay, PhysicalKey::V);
    assert!(!overlay.has_selection());
    press(&mut overlay, PhysicalKey::V, ModSet::SHIFT);
    assert_eq!(overlay.mode, SelectionMode::Line);
    press(&mut overlay, PhysicalKey::V, ModSet::CTRL);
    assert_eq!(overlay.mode, SelectionMode::Rect);
    assert!(overlay.selecting);
}

/// Esc drops a selection where it is (no scroll, cursor kept); only a
/// second Esc leaves.
#[test]
fn escape_clears_a_selection_before_it_leaves() {
    let mut overlay = CopyModeOverlay::new(5, 5, 80, 24);
    overlay.set_copy_viewport_top(100);
    plain(&mut overlay, PhysicalKey::K);
    press(&mut overlay, PhysicalKey::V, ModSet::SHIFT);
    plain(&mut overlay, PhysicalKey::K);
    assert!(overlay.has_selection());
    assert_eq!(
        plain(&mut overlay, PhysicalKey::Escape),
        OverlayCommand::Stay
    );
    assert!(!overlay.has_selection());
    assert_eq!(overlay.mode, SelectionMode::Char);
    assert_eq!((overlay.cursor_row, overlay.cursor_col), (3, 5));
    assert_eq!(
        plain(&mut overlay, PhysicalKey::Escape),
        OverlayCommand::Dismiss
    );
}

#[test]
fn scroll_and_jump_keys_ask_for_the_right_scroll_or_motion() {
    let mut overlay = CopyModeOverlay::new(5, 5, 80, 24);
    let ctrl = |overlay: &mut CopyModeOverlay, key| press(overlay, key, ModSet::CTRL);
    assert_eq!(
        ctrl(&mut overlay, PhysicalKey::U),
        OverlayCommand::ScrollViewport(-11)
    );
    assert_eq!(
        ctrl(&mut overlay, PhysicalKey::D),
        OverlayCommand::ScrollViewport(11)
    );
    assert_eq!(
        ctrl(&mut overlay, PhysicalKey::B),
        OverlayCommand::ScrollViewport(-23)
    );
    assert_eq!(
        ctrl(&mut overlay, PhysicalKey::F),
        OverlayCommand::ScrollViewport(23)
    );
    // A control chord never acts as its plain letter.
    assert_eq!(ctrl(&mut overlay, PhysicalKey::W), OverlayCommand::Stay);

    assert_eq!(
        plain(&mut overlay, PhysicalKey::G),
        OverlayCommand::ScrollViewport(-FAR)
    );
    assert_eq!((overlay.cursor_row, overlay.cursor_col), (0, 0));
    assert_eq!(
        press(&mut overlay, PhysicalKey::G, ModSet::SHIFT),
        OverlayCommand::ScrollViewport(FAR)
    );
    assert_eq!(overlay.cursor_row, 23);
    press(&mut overlay, PhysicalKey::M, ModSet::SHIFT);
    assert_eq!(overlay.cursor_row, 11);

    let OverlayCommand::Motion(req) = plain(&mut overlay, PhysicalKey::W) else {
        panic!("w asks the dispatcher for the next word");
    };
    assert_eq!(req.motion, CopyMotion::Row(RowMotion::WordForward));
    assert_eq!(plain(&mut overlay, PhysicalKey::Q), OverlayCommand::Dismiss);
}

/// `v`, then scrolling up two pages: the anchor stays on its terminal
/// cell, the highlight runs to the viewport's edge, and the copy request
/// names the anchor in full-screen rows.
#[test]
fn a_selection_keeps_its_anchor_cell_while_the_viewport_scrolls() {
    let mut overlay = CopyModeOverlay::new(3, 7, 80, 24);
    overlay.set_copy_viewport_top(100);
    plain(&mut overlay, PhysicalKey::V);
    overlay.set_copy_viewport_top(60);
    plain(&mut overlay, PhysicalKey::K);

    let shown = overlay.copy_selection();
    assert_eq!((shown.start_row, shown.start_col), (2, 7));
    assert_eq!((shown.end_row, shown.end_col), (23, 79));
    let OverlayCommand::Copy(req) = plain(&mut overlay, PhysicalKey::Y) else {
        panic!("y copies");
    };
    assert_eq!(
        req.mouse_anchor_screen,
        Some(ScreenSelectionPoint { col: 7, row: 103 })
    );
    assert_eq!((req.cursor_row, req.cursor_col), (2, 7));
}
