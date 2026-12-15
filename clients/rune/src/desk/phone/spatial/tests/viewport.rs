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
    assert_eq!(
        rt.state.phone.as_ref().unwrap().stage,
        [viewport[2], viewport[3]]
    );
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
            let (client, mut rt) = fixture(true);
            rt.poll = Some(Desk::poll);
            rt.set_viewport(size, 2.0);
            rt.update(|d, _| d.phone.as_mut().unwrap().keyboard = keyboard);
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
    let (client, mut rt) = fixture(true);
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
