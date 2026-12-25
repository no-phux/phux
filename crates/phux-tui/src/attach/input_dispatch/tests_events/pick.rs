// ---- the `phux pick` picker -------------------------------------------------

/// Pane 1 runs a `phux pick` of alpha, beta and gamma, and the loop has put
/// its picker up.
fn picking() -> (Env<'static>, crate::attach::pick_ask::PickAsks) {
    let title = b"\x1b]2;phux-ask[pick-7]:Which?s=alpha|beta|gamma\x07";
    let mut env = Env::new(CtxFixture::default()).published(&[(&tid(1), 80, 24, title)]);
    let mut picks = crate::attach::pick_ask::PickAsks::default();
    assert!(picks.settle(
        &mut env.fx.overlays,
        &env.panes,
        env.focused.as_ref(),
        &Theme::default()
    ));
    assert!(env.fx.overlays.asking(), "the picker is up");
    (env, picks)
}

/// The pane input the picker typed: pastes as text, keys by name.
fn typed(sent: &Sent) -> Vec<String> {
    sent.frames
        .iter()
        .filter_map(|frame| match frame {
            FrameKind::InputPaste { terminal_id, event } if *terminal_id == tid(1) => {
                Some(String::from_utf8_lossy(&event.data).into_owned())
            }
            FrameKind::InputKey { terminal_id, event } if *terminal_id == tid(1) => {
                Some(format!("{:?}", event.key))
            }
            _ => None,
        })
        .collect()
}

/// Typing filters the rows with the palette's ranker; Enter types the one
/// left into the pane, then Enter, as a question card answers the pick.
#[tokio::test]
async fn typing_filters_the_pick_and_enter_types_the_choice() {
    let (mut env, _) = picking();
    let sent = env
        .dispatch(vec![
            press(PhysicalKey::E, Some("e")),
            press(PhysicalKey::T, Some("t")),
            press(PhysicalKey::Enter, None),
        ])
        .await;
    assert_eq!(typed(&sent), ["beta", "Enter"]);
    assert!(!env.fx.overlays.is_active(), "the picker closed");
    assert_eq!(env.focused, Some(tid(1)), "focus never moves");
}

/// A title that a file left behind at a prompt answers nothing.
#[tokio::test]
async fn a_pick_in_front_of_the_shell_types_nothing() {
    let (mut env, _) = picking();
    if let Some(pane) = env.panes.get_mut(&tid(1)) {
        pane.shell_in_front = true;
    }
    let sent = env.dispatch(vec![press(PhysicalKey::Enter, None)]).await;
    assert!(typed(&sent).is_empty());
}

/// Escape cancels the pick: the pane gets Escape, which `phux pick` reads as
/// a cancel and exits 1.
#[tokio::test]
async fn escape_cancels_the_pick() {
    let (mut env, _) = picking();
    let sent = env.dispatch(vec![press(PhysicalKey::Escape, None)]).await;
    assert_eq!(typed(&sent), ["Escape"]);
    assert!(!env.fx.overlays.is_active());
}

/// A pick that stopped asking types nothing, and its picker comes down; one
/// still asking is not raised twice.
#[tokio::test]
async fn the_picker_lives_as_long_as_the_pick_asks() {
    let theme = Theme::default();
    let (mut env, mut picks) = picking();
    env.fx.overlays.dismiss();
    assert!(!picks.settle(
        &mut env.fx.overlays,
        &env.panes,
        env.focused.as_ref(),
        &theme
    ));
    assert!(
        !env.fx.overlays.is_active(),
        "an answered pick is not raised again"
    );

    let (mut env, mut picks) = picking();
    env.panes
        .values_mut()
        .for_each(|slot| slot.last_title.clear());
    assert!(picks.settle(
        &mut env.fx.overlays,
        &env.panes,
        env.focused.as_ref(),
        &theme
    ));
    assert!(!env.fx.overlays.is_active(), "the picker came down");

    let (mut env, _) = picking();
    env.panes
        .values_mut()
        .for_each(|slot| slot.last_title.clear());
    let sent = env.dispatch(vec![press(PhysicalKey::Enter, None)]).await;
    assert!(typed(&sent).is_empty(), "a stale answer: {:?}", sent.frames);
}

/// Only `phux pick`'s ask is a picker; another ask stays a question.
#[test]
fn another_ask_raises_no_picker() {
    let title = b"\x1b]2;phux-ask[deploy]:Ship?s=Yes|No\x07";
    let mut env = Env::new(CtxFixture::default()).published(&[(&tid(1), 80, 24, title)]);
    let mut picks = crate::attach::pick_ask::PickAsks::default();
    assert!(!picks.settle(
        &mut env.fx.overlays,
        &env.panes,
        env.focused.as_ref(),
        &Theme::default()
    ));
    assert!(!env.fx.overlays.is_active());
}
