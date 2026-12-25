// ---- typing after a pane was asked to close, before the server answers ------------

use phux_protocol::wire::frame::{CloseReason, CommandResult, ErrorCode};

/// Two panes side by side, the left one asked to close and not answered.
struct Closing {
    state: OwnedLoop,
    client: Connection,
    server: Connection,
    out: Vec<u8>,
    kill: u32,
}

impl Closing {
    async fn new() -> Self {
        let (state, client, server, out) = side_by_side_loop(&[]).await;
        let mut this = Self {
            state,
            client,
            server,
            out,
            kill: 0,
        };
        this.input(&["C-a", "x", "y"]).await;
        let sent = frames_sent(&mut this.client, &mut this.server).await;
        let kill = sent.iter().find_map(|frame| match frame {
            FrameKind::Command {
                request_id,
                command: Command::KillResource { terminal_id, .. },
            } if *terminal_id == ResourceId::local(1) => Some(*request_id),
            _ => None,
        });
        assert!(kill.is_some(), "the left pane is asked to close: {sent:?}");
        this.kill = kill.unwrap_or_default();
        this
    }

    async fn input(&mut self, chords: &[&str]) {
        let events = chords.iter().map(|chord| chord_press(chord)).collect();
        self.batch(events).await;
    }

    /// An empty batch is what the loop runs after each wake-up.
    async fn batch(&mut self, events: Vec<InputEvent>) {
        let sidebar = self.state.sidebar();
        let done = self
            .state
            .dispatch_batch(&mut self.client, &mut self.out, sidebar, events)
            .await;
        assert!(done.is_ok());
    }

    async fn answer(&mut self, frame: FrameKind) {
        let sidebar = self.state.sidebar();
        let done = self
            .state
            .on_server_frame(&mut self.client, &mut self.out, sidebar, Ok(frame))
            .await;
        assert!(done.is_ok());
        self.batch(Vec::new()).await;
    }

    async fn close(&mut self) {
        self.answer(FrameKind::ResourceClosed {
            terminal_id: ResourceId::local(1),
            exit_status: None,
            reason: CloseReason::Killed,
            signal: None,
        })
        .await;
    }

    /// The keys sent since the last look, with the pane each went to.
    async fn typed(&mut self) -> Vec<(u32, PhysicalKey)> {
        frames_sent(&mut self.client, &mut self.server)
            .await
            .into_iter()
            .filter_map(|frame| match frame {
                FrameKind::InputKey {
                    terminal_id: ResourceId::Local { id },
                    event,
                } => Some((id, event.key)),
                _ => None,
            })
            .collect()
    }

    fn painted(&mut self) -> String {
        String::from_utf8_lossy(&std::mem::take(&mut self.out)).into_owned()
    }
}

const A_RETURN: [&str; 2] = ["a", "Enter"];

fn a_return_in(pane: u32) -> Vec<(u32, PhysicalKey)> {
    vec![(pane, PhysicalKey::A), (pane, PhysicalKey::Enter)]
}

/// The pane left has the keys, once, in order, and before what follows.
#[tokio::test]
async fn typing_while_a_pane_closes_goes_to_the_pane_that_is_left() {
    let mut t = Closing::new().await;
    t.input(&A_RETURN).await;
    assert_eq!(
        t.typed().await,
        Vec::new(),
        "nothing goes to a closing pane"
    );
    t.close().await;
    assert_eq!(t.typed().await, a_return_in(2));
    t.input(&["b"]).await;
    assert_eq!(t.typed().await, vec![(2, PhysicalKey::B)]);
}

#[tokio::test]
async fn typing_goes_to_the_pane_that_the_server_refused_to_close() {
    let mut t = Closing::new().await;
    t.input(&A_RETURN).await;
    t.answer(FrameKind::CommandResult {
        request_id: t.kill,
        result: CommandResult::Error {
            code: ErrorCode::PermissionDenied,
            message: "no".to_owned(),
        },
    })
    .await;
    assert_eq!(t.typed().await, a_return_in(1));
}

/// The pane may still close, so it does not get them late either.
#[tokio::test(start_paused = true)]
async fn typing_is_left_out_and_said_when_no_answer_comes_in_time() {
    let mut t = Closing::new().await;
    t.input(&A_RETURN).await;
    tokio::time::advance(Duration::from_millis(4900)).await;
    t.batch(Vec::new()).await;
    assert!(!t.painted().contains("typing left out"));
    assert!(
        t.state.housekeeping_deadline().is_some(),
        "the loop wakes for it"
    );
    tokio::time::advance(Duration::from_millis(100)).await;
    t.batch(Vec::new()).await;
    assert!(t.painted().contains("typing left out"));
    assert_eq!(t.typed().await, Vec::new());
    t.input(&["b"]).await;
    assert_eq!(t.typed().await, vec![(1, PhysicalKey::B)]);
}

#[tokio::test]
async fn typing_is_left_out_and_said_when_the_user_goes_to_another_pane() {
    let mut t = Closing::new().await;
    t.input(&A_RETURN).await;
    t.input(&["C-a", "o", "b"]).await;
    assert!(t.painted().contains("typing left out"));
    t.close().await;
    assert_eq!(t.typed().await, vec![(2, PhysicalKey::B)]);
}

/// A paste that the closing pane would have taken whole may run commands in
/// the next one, which then asks first, as it does for any paste. The `y`
/// typed after it was not meant for that question.
#[tokio::test]
async fn a_kept_paste_is_asked_about_when_the_next_pane_would_run_it() {
    use phux_protocol::input::paste::{PasteEvent, PasteTrust};
    let mut t = Closing::new().await;
    let (left, right) = (ResourceId::local(1), ResourceId::local(2));
    publish_panes(
        &mut t.state,
        &[(&left, 30, 20, b"\x1b[?2004h"), (&right, 30, 20, b"")],
    );
    let paste = InputEvent::Paste(PasteEvent {
        trust: PasteTrust::Trusted,
        data: b"one\ntwo\n".to_vec(),
    });
    t.batch(vec![paste, chord_press("y")]).await;
    assert!(!t.state.overlays.is_active(), "not asked for the first");
    t.close().await;
    assert!(t.state.overlays.is_active(), "asked for the next");
    assert!(t.painted().contains("typing left out"), "the y");
    let sent = frames_sent(&mut t.client, &mut t.server).await;
    let is_typing = |frame: &FrameKind| {
        matches!(
            frame,
            FrameKind::InputPaste { .. } | FrameKind::InputKey { .. }
        )
    };
    assert!(!sent.iter().any(is_typing), "{sent:?}");
}

/// The next session says what the last one could not hand over.
#[tokio::test]
async fn typing_is_left_out_and_said_when_the_user_goes_to_another_session() {
    let mut t = Closing::new().await;
    t.input(&A_RETURN).await;
    t.state.switch_request = Some(crate::attach::input_dispatch::ReattachTarget::Create {
        name: "next".to_owned(),
        directory: None,
        host: None,
    });
    let sidebar = t.state.sidebar();
    let left = t
        .state
        .dispatch_batch(&mut t.client, &mut t.out, sidebar, vec![chord_press("b")])
        .await;
    let Ok(Step::Exit(LoopExit::SwitchTo { notice, .. })) = left else {
        panic!("the switch leaves the loop");
    };
    assert!(notice.is_some_and(|said| said.text.contains("typing left out")));
    assert_eq!(t.typed().await, Vec::new());
}

/// Going to another machine ends this client, so it waits for the keys.
#[tokio::test]
async fn a_switch_to_another_machine_waits_for_what_was_typed() {
    let mut t = Closing::new().await;
    t.input(&A_RETURN).await;
    t.state.host_switch_request = Some(("elsewhere".to_owned(), "main".to_owned()));
    t.batch(vec![InputEvent::Focus(FocusEvent::Gained)]).await;
    assert!(t.state.host_switch_request.take().is_some(), "still here");
    t.close().await;
    assert_eq!(t.typed().await, a_return_in(2));
}
