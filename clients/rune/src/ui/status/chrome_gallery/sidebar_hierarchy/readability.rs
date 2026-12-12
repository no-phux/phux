//! Focused layout and readability checks for current vs attention cues,
//! long session/row names, and quiet secondary detail across normal and
//! narrow windows.
use super::*;

#[test]
fn merged_long_session_omits_squeezed_place_and_keeps_attention_whole() {
    const TITLE: &str = "Review deployment logs and release qualification";
    const LONG_SESSION: &str = "Release engineering and nightly qualification";
    for size in [(1100, 720), (640, 360)] {
        for mode in ["normal", "large", "forced"] {
            let mut rt = window(size, true, mode);
            rt.update(|d, _| {
                d.views.spec.merge_single = true;
                let s = session(1, LONG_SESSION, 1);
                let p = pane(
                    1,
                    &s,
                    TITLE,
                    Some("~/workspace/release-engineering/nightly-qualification"),
                );
                let mut topology = crate::desk::topology(vec![s], vec![p]);
                server::terminal_resources(&mut topology);
                d.connection.topology = Some(topology);
            });
            crate::test_support::drive::settle(&mut rt);

            let row = crate::ui::element(
                &rt,
                &crate::ui::element_keys::sidebar_row(&ResourceId::local(1)),
            );
            assert!(
                rt.elements()
                    .iter()
                    .all(|e| e.key.as_deref() != Some("row-place")),
                "{size:?}/{mode}: long merged session must omit squeezed place fragments"
            );
            let session_el = crate::ui::element(&rt, "select-session-1");
            let tools = crate::ui::element(&rt, "session-tools");
            assert!(
                session_el.rect[0] + session_el.rect[2] <= tools.rect[0] + 0.01,
                "{size:?}/{mode}: session name overlaps tools"
            );

            // Attention replaces place and stays readable without clipping tools.
            rt.update(|d, _| {
                d.activities.apply(&agent(1, "opencode", "blocked"), &[]);
            });
            crate::test_support::drive::settle(&mut rt);
            let word = rt
                .elements()
                .into_iter()
                .find(|e| {
                    e.path.starts_with(&format!("{}/", row.path))
                        && e.key.as_deref() == Some("row-state-word")
                })
                .expect("attention word on merged single row");
            assert_eq!(word.text.as_deref(), Some("needs you"));
            if size.0 == 1100 || mode != "large" {
                assert!(
                    (word.visible[2] - word.rect[2]).abs() < 0.01,
                    "{size:?}/{mode}: attention word clipped: {word:?}"
                );
            }
            let tools = crate::ui::element(&rt, "session-tools");
            let close = crate::ui::element(
                &rt,
                &crate::ui::element_keys::session_close(SessionKey::new([1; 16]).unwrap()),
            );
            assert!(
                (close.visible[2] - close.rect[2]).abs() < 0.01,
                "{size:?}/{mode}: close button clipped when attention shows: {close:?}"
            );
            assert!(
                word.rect[0] + word.rect[2] <= tools.rect[0] + 0.01,
                "{size:?}/{mode}: attention word overlaps session tools"
            );
        }
    }

    // A short session name still shows a readable secondary place beside it.
    let mut rt = window((1100, 720), true, "normal");
    rt.update(|d, _| {
        d.views.spec.merge_single = true;
        let s = session(1, "work", 1);
        let p = pane(1, &s, TITLE, Some("~/workspace/api"));
        let mut topology = crate::desk::topology(vec![s], vec![p]);
        server::terminal_resources(&mut topology);
        d.connection.topology = Some(topology);
    });
    crate::test_support::drive::settle(&mut rt);
    let place = crate::ui::element(&rt, "row-place");
    let tools = crate::ui::element(&rt, "session-tools");
    assert!(place.rect[2] >= phux_design::tokens::SPACE.pointer_min);
    assert!(place.rect[0] + place.rect[2] <= tools.rect[0] + 0.01);
}

#[test]
fn one_line_rows_give_long_titles_full_width_and_quiet_caption_detail() {
    let s2 = phux_design::tokens::SPACE.s2;
    for (size, id) in [((640, 360), 1_u32), ((1100, 720), 4_u32)] {
        let rt = window(size, true, "normal");
        let row = crate::ui::element(
            &rt,
            &crate::ui::element_keys::sidebar_row(&ResourceId::local(id)),
        );
        let title = rt
            .elements()
            .into_iter()
            .find(|e| {
                e.path.starts_with(&format!("{}/", row.path))
                    && e.key.as_deref() == Some("sidebar-resource-title")
            })
            .expect("row title");
        let inner_right = row.rect[0] + row.rect[2] - s2;
        assert!(
            (title.rect[0] + title.rect[2] - inner_right).abs() < 0.5,
            "{size:?}: long title lost trailing width ({:?} vs inner_right {inner_right})",
            title.rect
        );
    }

    // Secondary path detail on a one-line row uses quiet caption type,
    // strictly smaller than the primary title, and keeps one-line row height.
    let rt = window((1100, 720), true, "normal");
    let row = crate::ui::element(
        &rt,
        &crate::ui::element_keys::sidebar_row(&ResourceId::local(5)),
    );
    let title = rt
        .elements()
        .into_iter()
        .find(|e| {
            e.path.starts_with(&format!("{}/", row.path))
                && e.key.as_deref() == Some("sidebar-resource-title")
        })
        .expect("row 5 title");
    let place = rt
        .elements()
        .into_iter()
        .find(|e| {
            e.path.starts_with(&format!("{}/", row.path)) && e.key.as_deref() == Some("row-place")
        })
        .expect("row 5 secondary place");
    assert!(
        place.text_style.unwrap().size < title.text_style.unwrap().size,
        "secondary place should step back in caption size"
    );
    assert!(
        (row.rect[3] - phux_design::tokens::SPACE.s8).abs() < 0.5,
        "one-line row height stays at s8"
    );
}

#[test]
fn folded_current_session_separates_attention_from_pane_count_and_clears_selection_edge() {
    for size in [(1100, 720), (640, 360)] {
        for mode in ["normal", "large", "forced"] {
            let mut rt = window(size, true, mode);
            state(&mut rt, "folded");

            let selections = rt
                .elements()
                .into_iter()
                .filter(|e| e.key.as_deref() == Some(crate::ui::element_keys::SIDEBAR_SELECTION))
                .count();
            assert_eq!(selections, 1, "{size:?}/{mode}: single current cue");

            let header = crate::ui::element(&rt, "session-1");
            let heading = crate::ui::element(&rt, "select-session-1");
            assert_eq!(heading.label.as_deref(), Some("Session phux, 1 needs you"));

            let name = rt
                .elements()
                .into_iter()
                .find(|e| {
                    e.path.starts_with(&format!("{}/", heading.path))
                        && e.text.as_deref() == Some("phux")
                })
                .expect("folded session name");
            assert!(
                name.rect[0] >= header.rect[0] + phux_design::tokens::SPACE.s2 - 0.01,
                "{size:?}/{mode}: folded name hugs selection pill edge: {:?} in {:?}",
                name.rect,
                header.rect
            );

            let attention = crate::ui::element(&rt, "session-attention");
            let tools = crate::ui::element(&rt, "session-tools");
            let count = rt
                .elements()
                .into_iter()
                .find(|e| {
                    e.path.starts_with(&format!("{}/", tools.path))
                        && e.label.as_deref() == Some("3 panes")
                })
                .expect("session pane count");
            let plus = crate::ui::element(
                &rt,
                &crate::ui::element_keys::session_new_terminal(SessionKey::new([1; 16]).unwrap()),
            );
            assert!(
                attention.rect[0] + attention.rect[2] + phux_design::tokens::SPACE.s1
                    <= count.rect[0] + 0.01,
                "{size:?}/{mode}: attention count and total pane count crowd each other"
            );
            assert!(
                count.rect[0] + count.rect[2] + phux_design::tokens::SPACE.s1
                    <= plus.rect[0] + 0.01,
                "{size:?}/{mode}: pane count sits flush against +"
            );
        }
    }
}

#[test]
fn split_members_mark_attention_separately_from_the_single_current_cue() {
    for size in [(1100, 720), (640, 360)] {
        for mode in ["normal", "large", "forced"] {
            let mut rt = window(size, true, mode);
            state(&mut rt, "split");

            let attention_marks: Vec<_> = rt
                .elements()
                .into_iter()
                .filter(|e| e.key.as_deref() == Some("sidebar-member-attention"))
                .collect();
            assert_eq!(
                attention_marks.len(),
                1,
                "{size:?}/{mode}: only the blocked member wears an attention mark"
            );
            let member2 = crate::ui::element(
                &rt,
                &crate::ui::element_keys::sidebar_member(&ResourceId::local(2)),
            );
            assert!(
                attention_marks[0]
                    .path
                    .starts_with(&format!("{}/", member2.path))
            );
            let tree = rt.accessibility_tree();
            assert!(
                tree.nodes
                    .iter()
                    .all(|(_, n)| n.author_id() != Some("sidebar-member-attention")),
                "member attention mark is decorative; label already names the state"
            );

            // Moving current selection onto @2 keeps its hit bounds stable
            // while moving only the single current-member underline.
            let before = [1, 2, 3].map(|id| {
                crate::ui::element(
                    &rt,
                    &crate::ui::element_keys::sidebar_member(&ResourceId::local(id)),
                )
                .rect
            });
            rt.update(|d, _| {
                d.connection.shown = Some(crate::desk::Shown {
                    resource: ResourceId::local(2),
                    view: None,
                });
            });
            crate::test_support::drive::settle(&mut rt);
            let after = [1, 2, 3].map(|id| {
                crate::ui::element(
                    &rt,
                    &crate::ui::element_keys::sidebar_member(&ResourceId::local(id)),
                )
                .rect
            });
            assert_eq!(after, before, "{size:?}/{mode}: member rects shifted");
            let current: Vec<_> = rt
                .elements()
                .into_iter()
                .filter(|e| e.key.as_deref() == Some("sidebar-current-member"))
                .collect();
            assert_eq!(current.len(), 1);
            assert!(current[0].path.starts_with(&format!("{}/", member2.path)));
        }
    }
}

#[test]
fn long_empty_session_name_stays_inside_heading_without_overlapping_tools() {
    let mut rt = window((640, 360), true, "normal");
    rt.update(|d, _| {
        let top = d.connection.topology.as_mut().unwrap();
        top.sessions[3].name = "Release engineering empty workspace".to_owned();
    });
    crate::test_support::drive::settle(&mut rt);
    let heading = crate::ui::element(&rt, "select-session-4");
    let tools = rt
        .elements()
        .into_iter()
        .find(|e| e.path.contains("/session-4/") && e.key.as_deref() == Some("session-tools"))
        .expect("empty session tools");
    for child in rt
        .elements()
        .into_iter()
        .filter(|e| e.path.starts_with(&format!("{}/", heading.path)) && e.text.is_some())
    {
        assert!(
            child.rect[0] + child.rect[2] <= tools.rect[0] + 0.01,
            "empty session text overlaps tools: {child:?} vs {tools:?}"
        );
    }
}
