use super::*;

/// The server's fresh cut after applying the client's proposed PTY size.
/// Put a prompt on its last row, where overlay controls previously hid it.
fn resized_prompt(client: &phux_client_runtime::Client, cols: u16, rows: u16) {
    let prompt = format!("\x1b[2J\x1b[{rows};1HPROMPT_READY> ");
    crate::wire_fixture::bootstrap(client, &id(1), [1, 2], [cols, rows], prompt.as_bytes());
}

fn assert_viewport(rt: &rune::Runtime<Desk>, rows: u16) {
    let viewport = geometry(rt, "phone-spatial-stage").rect;
    let typing = rt.state.phone_typing();
    for key in [
        "phone-navigation-toolbar",
        "phone-minimap",
        "phone-pane-picker",
    ] {
        assert!(
            rt.find(key).is_none(),
            "{key} must stay off the resting canvas"
        );
    }
    assert_flush_grid(rt, viewport);
    assert_eq!(rt.state.phone.stage, [viewport[2], viewport[3]]);
    let grid_top = rt.state.connection.origins[&id(1)][1];
    let last_row_bottom = grid_top + f32::from(rows) * rt.state.metrics().cell_h;
    assert!(
        last_row_bottom <= viewport[1] + viewport[3] + 0.5,
        "every proposed row fits in the canvas"
    );
    let more = geometry(rt, "phone-more").rect;
    assert!(more[2] >= 44.0 && more[3] >= 44.0);
    assert!(more[0] + more[2] <= rt.viewport().0);
    assert_eq!(rt.find("phone-accessory").is_some(), typing);
}

/// The stage runs edge to edge; the grid sits its margin inside it, so
/// column 1 clears the screen's rounded corner.
fn assert_flush_grid(rt: &rune::Runtime<Desk>, [x, y, w, h]: [f32; 4]) {
    let terminal = focus(rt);
    let m = crate::ui::PHONE_PAD;
    assert_eq!(x, 0.0);
    assert_eq!(w, geometry(rt, "phone-screen").rect[2]);
    assert_eq!(rt.state.connection.origins[&terminal], [x + m, y + m]);
    let area = [w - 2.0 * m, h - 2.0 * m];
    assert_eq!(rt.state.pane_area(&terminal), Some(area));
    assert_eq!(
        rt.state.connection.fitted[&terminal].0,
        rt.state.metrics().fit(area),
    );
}

#[test]
fn phone_sizes_keep_the_last_prompt_visible_with_and_without_the_keyboard() {
    for size in [(393.0, 852.0), (320.0, 568.0)] {
        for keyboard in [true, false] {
            let (client, mut rt) = fixture();
            rt.poll = Some(Desk::poll);
            rt.set_viewport(size, 2.0);
            rt.update(|d, _| d.phone.keyboard = keyboard);
            settle_springs(&mut rt);
            let ((cols, rows), _) = rt.state.connection.fitted[&id(1)];
            assert_viewport(&rt, rows);
            resized_prompt(&client, cols, rows);
            poll(&mut rt);
            settle_springs(&mut rt);
            let prompt = rt
                .elements()
                .into_iter()
                .find(|e| {
                    e.text
                        .as_deref()
                        .is_some_and(|s| s.contains("PROMPT_READY>"))
                })
                .expect("actual last-row prompt rendered");
            let viewport = geometry(&rt, "phone-spatial-stage").rect;
            assert!(
                prompt.visible[2] > 0.0 && prompt.visible[3] > 10.0,
                "prompt must not be clipped: {prompt:?}"
            );
            assert!(prompt.rect[1] >= viewport[1]);
            assert!(
                prompt.rect[1] + prompt.rect[3] <= viewport[1] + viewport[3],
                "prompt must not be beneath any action"
            );
            no_input(&client);
        }
    }
}

#[test]
fn a_single_terminal_keeps_more_and_gives_its_whole_stage_to_the_terminal() {
    let (client, mut rt) = fixture();
    rt.poll = Some(Desk::poll);
    show_tabs(&mut rt);
    tap(&mut rt, "phone-tab-1", 1.0);
    poll(&mut rt);
    settle_springs(&mut rt);
    assert!(rt.find("phone-minimap").is_none());
    assert!(rt.find("phone-more").is_some());
    assert!(rt.find("phone-navigation").is_none());
    assert!(rt.find("phone-pane-picker").is_none());
    let viewport = geometry(&rt, "phone-spatial-stage").rect;
    assert_flush_grid(&rt, viewport);
    no_input(&client);
}

/// phux-1v7vu.15: at real iPhone sizes, with the key bar or the composer
/// up, the grid sent to the server is drawn whole: its last column sits
/// unclipped inside the pane, the stage and the screen. Android's host
/// (Rune's own) takes the same fit.
#[test]
fn every_proposed_column_is_drawn_whole_at_iphone_sizes() {
    use crate::mobile::{HostKind, Platform};
    let cases = [(false, false), (true, false), (true, true)];
    // Portrait and landscape safe areas, `[top, right, bottom, left]`.
    let screens = [
        ((390.0, 844.0), [59.0, 0.0, 34.0, 0.0]),
        ((393.0, 852.0), [59.0, 0.0, 34.0, 0.0]),
        ((430.0, 932.0), [59.0, 0.0, 34.0, 0.0]),
        ((844.0, 390.0), [0.0, 59.0, 21.0, 59.0]),
    ];
    for (size, safe, host) in screens
        .into_iter()
        .flat_map(|(size, safe)| [HostKind::Native, HostKind::Rune].map(|h| (size, safe, h)))
    {
        for (keyboard, composer) in cases {
            let (client, mut rt) = fixture();
            rt.poll = Some(Desk::poll);
            rt.set_viewport(size, 3.0);
            rt.set_safe_area(safe);
            rt.update(|d, tx| {
                let target = phux_client_runtime::Target::uds("/tmp/not-used");
                d.native = Some(Platform::new(target, host));
                d.phone.keyboard = keyboard;
                if composer {
                    d.toggle_composer(tx);
                }
            });
            settle_springs(&mut rt);
            let case = format!("{size:?} {host:?} keyboard {keyboard} composer {composer}");
            assert_eq!(rt.state.active_composer().is_some(), composer, "{case}");
            let ((cols, rows), _) = rt.state.connection.fitted[&id(1)];
            let edge = format!("\x1b[2J\x1b[{rows};{cols}HZ");
            crate::wire_fixture::bootstrap(&client, &id(1), [1, 2], [cols, rows], edge.as_bytes());
            poll(&mut rt);
            settle_springs(&mut rt);
            let m = rt.state.metrics();
            let [x, _] = rt.state.connection.origins[&id(1)];
            let [w, _] = rt.state.pane_area(&id(1)).expect("laid out");
            let right = x + f32::from(cols) * m.cell_w;
            let stage = geometry(&rt, "phone-spatial-stage").rect;
            let screen = geometry(&rt, "phone-screen").rect;
            assert!(right <= x + w + 0.01, "{case}: {cols} cols past the pane");
            assert!(
                right <= stage[0] + stage[2] - crate::ui::PHONE_PAD + 0.01,
                "{case}"
            );
            assert!(right <= screen[0] + screen[2] && right <= size.0, "{case}");
            if host == HostKind::Rune {
                assert!(right <= size.0 - safe[1], "{case}: under the right inset");
                assert!(x >= safe[3], "{case}: under the left inset");
            }
            let last = rt
                .elements()
                .into_iter()
                .find(|e| e.text.as_deref() == Some("Z"))
                .unwrap_or_else(|| panic!("{case}: last column drawn"));
            assert!(
                (last.rect[0] - (right - m.cell_w)).abs() < 0.01,
                "{case}: {last:?} not in column {cols}"
            );
            assert!(
                last.visible[2] >= last.rect[2] - 0.01 && last.visible[3] > 0.0,
                "{case}: last column clipped: {last:?}"
            );
            no_input(&client);
        }
    }
}

/// A terminal's pane is painted over once with its ground, by its host:
/// each more such fill is a whole layer of overdraw on a phone (#4095).
#[test]
fn a_terminals_pane_fills_its_ground_once() {
    let (_client, mut rt) = fixture();
    let fills = |rt: &rune::Runtime<Desk>, n: u32| {
        let pane = geometry(rt, &crate::ui::element_keys::pane_card(&id(n))).rect;
        let scale = rt.env().scale;
        let covers = |rect: [f32; 4]| {
            (rect.iter().zip(pane)).all(|(side, points)| (side - points * scale).abs() < 1.0)
        };
        (rt.instances.iter())
            .filter(|i| covers(i.rect) && i.fill[3] >= 1.0)
            .count()
    };
    assert_eq!(fills(&rt, 1), 1, "at rest");
    // A pane just opened, held on its ground until its size comes.
    rt.poll = Some(Desk::poll);
    rt.frame(0.01);
    rt.update(|d, _| d.focus_pane(&id(2)));
    rt.frame(0.01);
    assert!(rt.state.phone_holds_grid(&id(2), (80, 24)));
    assert_eq!(fills(&rt, 2), 1, "held");
}
