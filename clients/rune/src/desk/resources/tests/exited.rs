//! A pane its server keeps after its program exited (ADR-0124): it stays in
//! its split under a line saying how it ended, and Return closes it.

use super::*;
use phux_protocol::ids::{ActivationId, ServerInstance};
use phux_protocol::wire::frame::{ActivationInfo, ExecState, Outcome};

fn activation(state: ExecState, outcome: Option<Outcome>) -> ActivationInfo {
    ActivationInfo::new(ActivationId::new(1), ServerInstance::new([2; 16]), state)
        .with_outcome(outcome)
}

/// `1` runs; `2` exited 3 and is kept. `which` has the keyboard.
fn split_with_an_exited_pane(which: u32) -> (Arc<Client>, Runtime<Desk>) {
    let [running, exited] = mirrors([ResourceKind::Terminal; 2]);
    let records = [
        running.with_activation(Some(activation(ExecState::Running, None))),
        exited.with_activation(Some(activation(
            ExecState::Completed,
            Some(Outcome::Exited(3)),
        ))),
    ];
    let (client, mut rt) = fixture(&records, &doc(split(1, 2)));
    rt.update(|d, _| d.focus_pane(&id(which)));
    step(&mut rt);
    outbound(&client);
    (client, rt)
}

fn enter(client: &Client, rt: &mut Runtime<Desk>) -> Vec<FrameKind> {
    rt.key(crate::keys::plain(Key::Enter));
    step(rt);
    outbound(client)
}

fn closes(frames: &[FrameKind]) -> bool {
    frames.iter().any(|frame| {
        matches!(
            frame,
            FrameKind::Command {
                command: Command::ResourceTerminate { .. } | Command::ArrangementReplace { .. },
                ..
            }
        )
    })
}

fn typed(frames: &[FrameKind]) -> bool {
    (frames.iter()).any(|frame| matches!(frame, FrameKind::InputKey { .. }))
}

#[test]
fn an_exited_pane_says_how_it_ended_and_return_closes_it() {
    let (client, mut rt) = split_with_an_exited_pane(2);
    assert!(rt.state.exited(&id(1)).is_none(), "a running pane is not");
    assert_eq!(
        rt.state
            .exited(&id(2))
            .map(crate::desk::exited::Exited::line),
        Some("exited 3".to_owned())
    );
    assert!(
        rt.find(&format!("pane-exited-{}", id(2))).is_some(),
        "the line shows on the pane"
    );
    assert!(rt.find(&format!("pane-exited-{}", id(1))).is_none());
    let frames = enter(&client, &mut rt);
    assert!(!typed(&frames), "Return types nothing into it: {frames:?}");
    assert!(closes(&frames), "Return closes it: {frames:?}");
}

#[test]
fn return_on_a_running_pane_beside_an_exited_one_still_types() {
    let (client, mut rt) = split_with_an_exited_pane(1);
    let frames = enter(&client, &mut rt);
    assert!(typed(&frames), "{frames:?}");
    assert!(!closes(&frames), "{frames:?}");
}

#[test]
fn a_click_closes_an_exited_pane() {
    let (client, mut rt) = split_with_an_exited_pane(1);
    let card = crate::ui::element_keys::pane_card(&id(2));
    let (x, y) = rt.find(&card).expect("the exited pane's card");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0);
    step(&mut rt);
    assert!(closes(&outbound(&client)), "the click closes it");
}
