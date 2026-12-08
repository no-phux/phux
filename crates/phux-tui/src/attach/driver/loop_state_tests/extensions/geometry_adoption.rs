//! Regression sequences accepted from the independent native TUI review.
use super::*;
use crate::layout::{ArrangementDoc, LayoutNode, Slot, SplitDir};
use phux_protocol::input::{
    InputEvent,
    key::ModSet,
    mouse::{MouseAction, MouseButton, MouseEvent},
};

fn pointer(action: MouseAction, x: u16) -> InputEvent {
    InputEvent::Mouse(MouseEvent {
        action,
        button: MouseButton::Left,
        mods: ModSet::empty(),
        x: f64::from(x),
        y: 5.0,
    })
}
async fn input(
    state: &mut SessionLoop,
    client: &mut Connection,
    out: &mut Vec<u8>,
    events: Vec<InputEvent>,
) {
    state
        .dispatch_batch(client, out, state.sidebar(), events)
        .await
        .unwrap();
}
fn divider(state: &SessionLoop, right: &ResourceId) -> u16 {
    state.view_key(state.sidebar()).rects[right].x - 1
}
async fn grab(
    state: &mut SessionLoop,
    client: &mut Connection,
    out: &mut Vec<u8>,
    right: &ResourceId,
) -> u16 {
    let x = divider(state, right);
    input(
        state,
        client,
        out,
        vec![
            pointer(MouseAction::Press, x),
            pointer(MouseAction::Motion, x + 5),
        ],
    )
    .await;
    assert!(
        matches!(&state.drag, Some(crate::attach::input_dispatch::DragGrab::Divider(grab)) if !grab.retired)
    );
    x
}
async fn adopt(state: &mut SessionLoop, client: &mut Connection, out: &mut Vec<u8>) {
    state.arrangement_read_owed = true;
    state
        .settle_arrangement_read(
            client,
            out,
            state.sidebar(),
            &mut RepaintAccumulator::default(),
        )
        .await
        .unwrap();
}
async fn add_third(socket: &std::path::Path) -> ResourceId {
    let mut control = Connection::connect(socket).await.unwrap();
    let inventory =
        phux_client::org::fetch(&mut control, phux_protocol::wire::frame::OrgFilter::All, 1)
            .await
            .unwrap();
    let session = inventory
        .sessions
        .iter()
        .find(|session| session.name == "portable")
        .unwrap()
        .key;
    phux_client::org::create_resource(
        &mut control,
        session,
        phux_protocol::ResourceKind::Terminal,
        Some(LaunchSpec::new(vec!["/bin/cat".into()])),
        LaunchMode::Immediate,
    )
    .await
    .unwrap()
    .target
    .unwrap()
    .resource
}
fn pair(a: &ResourceId, b: &ResourceId, dir: SplitDir) -> LayoutNode {
    crate::layout::split_at(&LayoutNode::Leaf(a.clone()), a, b, dir, 0.5).unwrap()
}
async fn write(socket: &std::path::Path, state: &SessionLoop, document: &ArrangementDoc) {
    let mut control = Connection::connect(socket).await.unwrap();
    phux_client::layout_ops::LayoutOps::new(
        &mut control,
        state.peers.focused_session.unwrap(),
        4000,
    )
    .write_and_confirm(document)
    .await
    .unwrap();
}
async fn await_doorbell(
    state: &mut SessionLoop,
    client: &mut Connection,
    out: &mut Vec<u8>,
    expected: &ResourceId,
) {
    tokio::time::timeout(Duration::from_secs(3), async {
        // on_server_frame may settle the owed read in the same native burst.
        while !state.arrangement_read_owed
            && !crate::layout::leaves(
                state.mirror.workspace.groups[0]
                    .state
                    .tree
                    .as_ref()
                    .unwrap(),
            )
            .contains(expected)
        {
            let frame = client.recv().await;
            state
                .on_server_frame(client, out, state.sidebar(), frame)
                .await
                .unwrap();
        }
    })
    .await
    .expect("real ArrangementChanged doorbell arrived");
}
async fn focus(
    state: &mut SessionLoop,
    client: &mut Connection,
    out: &mut Vec<u8>,
    pane: &ResourceId,
) {
    for _ in 0..3 {
        if state.mirror.focused_resource.as_ref() == Some(pane) {
            return;
        }
        key(state, client, out, "C-a").await;
        key(state, client, out, "o").await;
    }
    assert_eq!(state.mirror.focused_resource.as_ref(), Some(pane));
}

#[test]
fn portable_geometry_arrangement_read_retires_old_motion_and_preserves_metadata_slot_ratios() {
    phux_server_testkit::run_local(async {
        let temp = tempfile::tempdir().unwrap();
        let socket = temp.path().join("geometry-read.sock");
        let (shutdown, server) = spawn_server_seed_pty_no_cmd(socket.clone(), None);
        drop(wait_for_raw_socket(&socket, SOCKET_CONNECT_DEADLINE).await);
        let (a, b, _) = seed(&socket).await;
        let c = add_third(&socket).await;
        let package = Package::new(Vec::new());
        let cfg = std::fs::read_to_string(&package.config).unwrap();
        std::fs::write(
            &package.config,
            format!("{cfg}\n[keybindings.prefix-table]\nt = 'next-split-tab'\n"),
        )
        .unwrap();
        let (mut state, mut client, mut out) = Box::pin(open(&socket)).await;
        package.install(&mut state);
        state.viewport_dims = (160, 40);
        let x = grab(&mut state, &mut client, &mut out, &b).await;
        let mut next = state.mirror.workspace.clone();
        next.groups[0].state.tree = Some(pair(&a, &c, SplitDir::Horizontal));
        write(&socket, &state, &next).await;
        await_doorbell(&mut state, &mut client, &mut out, &c).await;
        adopt(&mut state, &mut client, &mut out).await;
        assert!(
            matches!(&state.drag, Some(crate::attach::input_dispatch::DragGrab::Divider(grab)) if grab.retired)
        );
        let before = state.view_key(state.sidebar()).rects;
        input(
            &mut state,
            &mut client,
            &mut out,
            vec![pointer(MouseAction::Motion, x + 20)],
        )
        .await;
        assert_eq!(
            state.view_key(state.sidebar()).rects,
            before,
            "old press cannot resize H(a,c)"
        );
        input(
            &mut state,
            &mut client,
            &mut out,
            vec![pointer(MouseAction::Release, x + 20)],
        )
        .await;
        assert!(state.drag.is_none());
        prove_metadata_and_slots(&socket, &mut state, &mut client, &mut out, [&a, &b, &c]).await;
        drop((state, client));
        join_after_shutdown(shutdown, server).await;
    });
}

async fn prove_metadata_and_slots(
    socket: &std::path::Path,
    state: &mut SessionLoop,
    client: &mut Connection,
    out: &mut Vec<u8>,
    panes: [&ResourceId; 3],
) {
    let [a, b, c] = panes;
    let mut next = state.mirror.workspace.clone();
    next.slots
        .retain(|slot| !slot.strip.contains(a) && !slot.strip.contains(b));
    next.slots.push(Slot {
        strip: vec![a.clone(), b.clone()],
        shown: 0,
        default: 0,
    });
    write(socket, state, &next).await;
    adopt(state, client, out).await;
    focus(state, client, out, a).await;
    let x = grab(state, client, out, c).await;
    input(
        state,
        client,
        out,
        vec![pointer(MouseAction::Release, x + 5)],
    )
    .await;
    let seam = divider(state, c);
    let mut metadata = state.mirror.workspace.clone();
    metadata.groups[0].name = "only metadata".into();
    metadata
        .slots
        .iter_mut()
        .find(|slot| slot.strip.contains(a))
        .unwrap()
        .default = 1;
    write(socket, state, &metadata).await;
    adopt(state, client, out).await;
    assert_eq!(
        divider(state, c),
        seam,
        "name/default choice keeps private ratios"
    );
    let slot = state.mirror.workspace.slot_of(a).expect("real native slot");
    assert_eq!(slot.strip, vec![a.clone(), b.clone()]);
    let expected = if state.mirror.focused_resource.as_ref() == Some(a) {
        b
    } else {
        assert_eq!(state.mirror.focused_resource.as_ref(), Some(b));
        a
    };
    key(state, client, out, "C-a").await;
    key(state, client, out, "t").await;
    assert_eq!(
        state.mirror.focused_resource.as_ref(),
        Some(expected),
        "native slot choice actually advanced"
    );
    assert_eq!(
        divider(state, c),
        seam,
        "local slot selection keeps private ratios"
    );
}

#[test]
fn portable_geometry_async_bound_move_then_old_motion_same_batch_is_not_reinterpreted() {
    phux_server_testkit::run_local(async {
        let temp = tempfile::tempdir().unwrap();
        let socket = temp.path().join("geometry-move.sock");
        let (shutdown, server) = spawn_server_seed_pty_no_cmd(socket.clone(), None);
        drop(wait_for_raw_socket(&socket, SOCKET_CONNECT_DEADLINE).await);
        let (a, b, _) = seed(&socket).await;
        let c = add_third(&socket).await;
        let (mut state, mut client, mut out) = Box::pin(open(&socket)).await;
        let package = Package::new(Vec::new());
        let ResourceId::Local { id } = a else {
            unreachable!()
        };
        let cfg = std::fs::read_to_string(&package.config).unwrap();
        std::fs::write(
            &package.config,
            format!(
                "{cfg}\n[keybindings.prefix-table]\nm = {{action = 'move-pane', target = {id}}}\n"
            ),
        )
        .unwrap();
        package.install(&mut state);
        state.viewport_dims = (160, 40);
        let mut initial = state.mirror.workspace.clone();
        initial.groups[0].state.tree = Some(LayoutNode::Split {
            dir: SplitDir::Horizontal,
            ratio: 0.5,
            left: Box::new(LayoutNode::Leaf(a.clone())),
            right: Box::new(pair(&b, &c, SplitDir::Vertical)),
        });
        write(&socket, &state, &initial).await;
        adopt(&mut state, &mut client, &mut out).await;
        focus(&mut state, &mut client, &mut out, &b).await;
        let x = grab(&mut state, &mut client, &mut out, &b).await;
        input(
            &mut state,
            &mut client,
            &mut out,
            vec![
                chord_press("C-a"),
                chord_press("m"),
                pointer(MouseAction::Motion, x + 20),
            ],
        )
        .await;
        assert!(
            matches!(&state.drag, Some(crate::attach::input_dispatch::DragGrab::Divider(grab)) if grab.retired)
        );
        assert_eq!(
            state.mirror.workspace.groups[0].state.tree,
            Some(LayoutNode::Split {
                dir: SplitDir::Horizontal,
                ratio: 0.5,
                left: Box::new(pair(&a, &b, SplitDir::Horizontal)),
                right: Box::new(LayoutNode::Leaf(c)),
            }),
            "native move committed the expected canonical root-path replacement"
        );
        assert!(
            matches!(
                state.mirror.geometry.project(&state.mirror.workspace),
                std::borrow::Cow::Borrowed(_)
            ),
            "old motion cannot establish a replacement-tree override"
        );
        input(
            &mut state,
            &mut client,
            &mut out,
            vec![pointer(MouseAction::Release, x + 20)],
        )
        .await;
        assert!(state.drag.is_none());
        drop((state, client));
        join_after_shutdown(shutdown, server).await;
    });
}
