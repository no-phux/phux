//! Two actual native attaches: local ratios never enter the shared document.
use super::*;
use phux_protocol::input::{
    InputEvent,
    focus::FocusEvent,
    key::ModSet,
    mouse::{MouseAction, MouseButton, MouseEvent},
};

type Rects = std::collections::HashMap<ResourceId, crate::layout::Rect>;

struct View {
    state: Box<SessionLoop>,
    client: Connection,
    out: Vec<u8>,
}
impl View {
    async fn open(socket: &std::path::Path, viewport: (u16, u16)) -> Self {
        let (mut state, client, out) = Box::pin(open(socket)).await;
        state.sidebar_enabled = false;
        state.viewport_dims = viewport;
        Self {
            state: Box::new(state),
            client,
            out,
        }
    }
    fn rects(&self) -> Rects {
        self.state.view_key(self.state.sidebar()).rects
    }
    async fn key(&mut self, chord: &str) {
        key(&mut self.state, &mut self.client, &mut self.out, chord).await;
    }
    async fn dismiss(&mut self) {
        while self.state.overlays.is_active() {
            self.key("Escape").await;
        }
    }
    async fn input(&mut self, event: InputEvent) {
        self.state
            .dispatch_batch(
                &mut self.client,
                &mut self.out,
                self.state.sidebar(),
                vec![event],
            )
            .await
            .unwrap();
    }
    async fn pointer(&mut self, action: MouseAction, x: u16) {
        self.input(InputEvent::Mouse(MouseEvent {
            action,
            button: MouseButton::Left,
            mods: ModSet::empty(),
            x: f64::from(x),
            y: 5.0,
        }))
        .await;
    }
    async fn flush(&mut self, pane: &ResourceId) {
        let id = self.state.next_request_id;
        self.state.next_request_id += 1;
        let (_, frames) = self
            .client
            .request(
                id,
                Command::GetScreen {
                    terminal_id: pane.clone(),
                    request_scrollback: None,
                    cells: false,
                    format: 0,
                },
            )
            .await
            .unwrap()
            .into_parts();
        for frame in frames {
            self.state
                .on_server_frame(
                    &mut self.client,
                    &mut self.out,
                    self.state.sidebar(),
                    Ok(frame),
                )
                .await
                .unwrap();
        }
    }
    async fn read_arrangement(&mut self) {
        self.state.arrangement_read_owed = true;
        self.state
            .settle_arrangement_read(
                &mut self.client,
                &mut self.out,
                self.state.sidebar(),
                &mut RepaintAccumulator::default(),
            )
            .await
            .unwrap();
    }
}

struct Proof {
    views: [View; 2],
    socket: std::path::PathBuf,
    a: ResourceId,
    b: ResourceId,
    canonical: crate::layout::ArrangementDoc,
    before: Rects,
    other: Rects,
    record: phux_protocol::wire::frame::ArrangementValue,
    package: Option<Package>,
}
impl Proof {
    async fn new(socket: &std::path::Path, a: ResourceId, b: ResourceId) -> Self {
        let mut first = View::open(socket, (160, 40)).await;
        let second = View::open(socket, (124, 32)).await;
        if first.state.mirror.focused_resource.as_ref() != Some(&a) {
            first.key("C-a").await;
            first.key("o").await;
        }
        assert_eq!(first.state.mirror.focused_resource.as_ref(), Some(&a));
        let canonical = first.state.mirror.workspace.clone();
        let before = first.rects();
        let other = second.rects();
        let record = Self::stored(socket, &first.state).await;
        Self {
            views: [first, second],
            socket: socket.to_owned(),
            a,
            b,
            canonical,
            before,
            other,
            record,
            package: None,
        }
    }
    async fn stored(
        socket: &std::path::Path,
        state: &SessionLoop,
    ) -> phux_protocol::wire::frame::ArrangementValue {
        let mut control = Connection::connect(socket).await.unwrap();
        phux_client::layout_ops::LayoutOps::new(
            &mut control,
            state.peers.focused_session.unwrap(),
            9000,
        )
        .read_arrangement()
        .await
        .unwrap()
        .stored
    }
    async fn assert_private(&mut self) {
        let [first, second] = &mut self.views;
        first.flush(&self.a).await;
        second.flush(&self.a).await;
        assert_eq!(
            second.rects(),
            self.other,
            "the other native view never borrows this client's ratios"
        );
        assert_eq!(first.state.mirror.workspace, self.canonical);
        assert_eq!(
            Self::stored(&self.socket, &first.state).await,
            self.record,
            "resize emits no arrangement write"
        );
    }
    async fn keyboard(&mut self) {
        let first = &mut self.views[0];
        first.key("C-a").await;
        first.key("S-r").await;
        assert_eq!(first.state.settings.resolver.active_mode(), Some("resize"));
        first.key("S-l").await;
        first.key("Escape").await;
        assert!(first.rects()[&self.b].x > self.before[&self.b].x);
        let after = first.rects();
        self.assert_private().await;
        assert_eq!(
            self.views[0].rects(),
            after,
            "ordinary output retains local geometry"
        );
    }
    async fn mouse(&mut self) {
        let first = &mut self.views[0];
        // Native input-holder notices must not mask the pointer stage.
        first.dismiss().await;
        let divider = first.rects()[&self.b].x - 1;
        first.pointer(MouseAction::Press, divider).await;
        assert!(
            first.state.drag.is_some(),
            "hit-test uses the projected divider"
        );
        first.pointer(MouseAction::Motion, divider + 10).await;
        first.pointer(MouseAction::Release, divider + 10).await;
        assert!(first.state.drag.is_none());
        assert!(first.rects()[&self.b].x > divider + 1);
        self.assert_private().await;
    }
    async fn abandonment(&mut self) {
        let first = &mut self.views[0];
        let divider = first.rects()[&self.b].x - 1;
        first.pointer(MouseAction::Press, divider).await;
        first.pointer(MouseAction::Motion, divider + 4).await;
        let abandoned = first.rects();
        first.input(InputEvent::Focus(FocusEvent::Lost)).await;
        assert!(first.state.drag.is_none(), "focus loss abandons the grab");
        assert_eq!(first.rects(), abandoned);
        self.assert_private().await;
        self.views[0]
            .input(InputEvent::Focus(FocusEvent::Gained))
            .await;
    }
    async fn captured_plugin_and_reload(&mut self) {
        let package = Package::new(vec![Effect::ResizePane {
            direction: ResizeDirection::Right,
            amount: 3,
        }]);
        let config = std::fs::read_to_string(&package.config).unwrap();
        std::fs::write(&package.config, format!("{config}\n[keybindings.prefix-table]\nv = 'close-view'\ny = {{action = 'split-pane', direction = 'vertical', resource = '{}'}}\n", self.b)).unwrap();
        let first = &mut self.views[0];
        let before = first.rects();
        package.install(&mut first.state);
        first.state.sidebar_enabled = false;
        assert_eq!(
            first.rects(),
            before,
            "catalog/config replacement retains geometry"
        );
        first.key("C-A-f").await;
        drive(
            &mut first.state,
            &mut first.client,
            &mut first.out,
            |state| !state.plugin_sessions.busy() && package.replies().len() == 1,
        )
        .await;
        assert_eq!(
            package.replies()[0].result,
            crate::attach::plugin_session::success(EffectValue::Resized)
        );
        assert!(first.rects()[&self.b].x > before[&self.b].x);
        self.assert_private().await;
        self.package = Some(package);
    }
    async fn topology(&mut self) {
        let [first, second] = &mut self.views;
        // A -> leaf -> A through ordinary native close/reopen bindings must
        // not revive old overrides, even for the same group and executions.
        first.dismiss().await;
        first.key("C-a").await;
        first.key("o").await;
        assert_eq!(first.state.mirror.focused_resource.as_ref(), Some(&self.b));
        first.key("C-a").await;
        first.key("v").await;
        assert_eq!(first_group_panes(&first.state), 1);
        first.key("C-a").await;
        first.key("y").await;
        drive(
            &mut first.state,
            &mut first.client,
            &mut first.out,
            |state| first_group_panes(state) == 2 && state.mirror.pending_splits.is_empty(),
        )
        .await;
        first.read_arrangement().await;
        second.read_arrangement().await;
        assert_eq!(
            first.rects(),
            self.before,
            "topology restoration cannot revive private ratios"
        );
        assert_eq!(second.rects(), self.other);
        let current = Self::stored(&self.socket, &first.state).await;
        assert_ne!(
            current.revision, self.record.revision,
            "native topology edits were published"
        );
        assert_eq!(current.key, self.record.key);
        assert_eq!(
            first.state.mirror.workspace.groups[0].state.tree, self.canonical.groups[0].state.tree,
            "fresh server read contains canonical ratios only"
        );
    }
}

#[test]
fn portable_geometry_is_private_for_keyboard_mouse_plugin_and_later_topology() {
    phux_server_testkit::run_local(async {
        let temp = tempfile::tempdir().unwrap();
        let socket = temp.path().join("geometry.sock");
        let (shutdown, server) = spawn_server_seed_pty_no_cmd(socket.clone(), None);
        drop(wait_for_raw_socket(&socket, SOCKET_CONNECT_DEADLINE).await);
        let (a, b, _) = seed(&socket).await;
        let mut proof = Proof::new(&socket, a, b).await;
        proof.keyboard().await;
        proof.mouse().await;
        proof.abandonment().await;
        proof.captured_plugin_and_reload().await;
        proof.topology().await;
        drop(proof);
        join_after_shutdown(shutdown, server).await;
    });
}
