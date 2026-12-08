use phux_protocol::caps::{BootstrapLimits, BootstrapProfile, ClientCapabilities};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::*;
use crate::runtime::test_support::owner_peer;

const LONG: Duration = Duration::from_secs(600);
const PANE: ClientId = ClientId(9);

struct World {
    state: SharedState,
    terminal: WireResourceId,
}

impl World {
    fn new() -> Self {
        let state = SharedState::new();
        let (handle, _) = crate::runtime::apps::terminal::test_support::stub_terminal();
        let terminal = state.with_mut(|s| {
            let (_, pane) = s.seed_session("main");
            s.register_resource_handle(pane, handle, CancellationToken::new())
                .unwrap()
        });
        Self { state, terminal }
    }

    /// Client `id` attached to the pane and typing in it, taking clipboard
    /// requests when `offers`.
    fn typist(&self, id: u64, offers: bool) -> (CommandContext, mpsc::Receiver<Outbound>) {
        let (tx, rx) = mpsc::channel(4);
        self.state.with_mut(|s| {
            s.clients_mut()
                .set_peer_identity(ClientId(id), owner_peer());
            s.attach(
                ClientId(id),
                "main",
                tx.clone(),
                ClientCapabilities::new().with_clipboard(offers),
                BootstrapProfile::SynthesizedVtRaw,
                BootstrapLimits::default(),
            )
            .unwrap();
            s.note_controller(&self.terminal, ClientId(id));
        });
        (CommandContext::for_test(&self.state, ClientId(id), &tx), rx)
    }

    async fn run(&self, op: ClipboardOp) -> CommandResult {
        let (tx, _rx) = mpsc::channel(1);
        let ctx = CommandContext::for_test(&self.state, PANE, &tx);
        handle(&ctx, self.terminal.clone(), op).await
    }

    async fn paste(&self, deadline: Duration) -> CommandResult {
        let (tx, _rx) = mpsc::channel(1);
        let ctx = CommandContext::for_test(&self.state, PANE, &tx);
        paste(&ctx, self.terminal.clone(), deadline).await
    }

    fn reply(&self, client: u64, text: &str) -> Option<ClipboardData> {
        self.state.with_mut(|s| {
            s.clipboard_pastes_mut().take_reply(
                ClientId(client),
                &self.terminal,
                ClipboardData(text.to_owned()),
            )
        })
    }

    fn pending(&self) -> usize {
        self.state
            .with_mut(|s| s.clipboard_pastes_mut().pending.len())
    }
}

fn code(result: CommandResult) -> ErrorCode {
    match result {
        CommandResult::Error { code, .. } => code,
        other => panic!("expected an error, got {other:?}"),
    }
}

async fn asked(mailbox: &mut mpsc::Receiver<Outbound>) -> Option<String> {
    match mailbox.recv().await {
        Some(Outbound::Frame(FrameKind::Event {
            terminal: Some(_),
            event: AgentEvent::Clipboard { text },
            stamp: None,
        })) => text,
        other => panic!("expected a clipboard event, got {other:?}"),
    }
}

#[tokio::test]
async fn a_copy_reaches_only_the_typist_that_takes_it() {
    let world = World::new();
    let copy = |text: &str| {
        world.run(ClipboardOp::Copy {
            text: text.to_owned(),
        })
    };
    assert_eq!(code(copy("hi").await), ErrorCode::ClientNotFound);
    let (_old, mut old) = world.typist(1, false);
    assert_eq!(code(copy("hi").await), ErrorCode::ClientNotFound);
    let (_ctx, mut mailbox) = world.typist(2, true);
    assert_eq!(copy("hi").await, CommandResult::Ok);
    assert_eq!(asked(&mut mailbox).await.as_deref(), Some("hi"));
    let big = "x".repeat(MAX_CLIPBOARD_TEXT + 1);
    assert_eq!(code(copy(&big).await), ErrorCode::InvalidCommand);
    assert!(old.try_recv().is_err() && mailbox.try_recv().is_err());
}

#[tokio::test]
async fn a_paste_takes_the_asked_clients_reply_instead_of_the_pane() {
    let world = World::new();
    let (_other, _other_rx) = world.typist(2, true);
    let (_ctx, mut mailbox) = world.typist(1, true);
    let answered = async {
        assert_eq!(asked(&mut mailbox).await, None);
        // Another client's reply still goes to the pane.
        assert!(world.reply(2, "theirs").is_some());
        assert!(world.reply(1, "mine").is_none());
    };
    let (result, ()) = tokio::join!(world.run(ClipboardOp::Paste), answered);
    assert_eq!(
        result,
        CommandResult::OkWith(CommandValue::Bytes(b"mine".to_vec()))
    );
    // Nothing waits now: the pane's own read gets the next reply.
    assert!(world.reply(1, "again").is_some());
    assert_eq!(world.pending(), 0);
}

#[tokio::test]
async fn a_refusal_names_why_and_only_the_asked_client_can_refuse() {
    let world = World::new();
    let (other, _other_rx) = world.typist(2, true);
    let (typist, mut mailbox) = world.typist(1, true);
    for (reason, expected) in [
        (ClipboardRefusal::Disabled, ErrorCode::PermissionDenied),
        (ClipboardRefusal::Declined, ErrorCode::PermissionDenied),
        (ClipboardRefusal::Unavailable, ErrorCode::Unavailable),
    ] {
        let refused = async {
            asked(&mut mailbox).await;
            let refuse = ClipboardOp::Refuse { reason };
            let terminal = world.terminal.clone();
            let theirs = handle(&other, terminal.clone(), refuse.clone()).await;
            assert_eq!(code(theirs), ErrorCode::NotFound);
            // A second paste while one waits.
            assert_eq!(
                code(world.run(ClipboardOp::Paste).await),
                ErrorCode::ResourceExhausted
            );
            assert_eq!(handle(&typist, terminal, refuse).await, CommandResult::Ok);
        };
        let (result, ()) = tokio::join!(world.run(ClipboardOp::Paste), refused);
        let CommandResult::Error { code, message } = result else {
            panic!("pasted: {result:?}");
        };
        assert_eq!(code, expected);
        if reason == ClipboardRefusal::Disabled {
            assert!(message.contains("defaults.clipboard-read"), "{message}");
        }
    }
    assert_eq!(world.pending(), 0);
}

#[tokio::test(start_paused = true)]
async fn no_answer_and_a_detach_end_the_wait() {
    let world = World::new();
    let (_ctx, mut mailbox) = world.typist(1, true);
    assert_eq!(code(world.paste(DEADLINE).await), ErrorCode::Unavailable);
    asked(&mut mailbox).await;
    assert_eq!(world.pending(), 0);

    let started = tokio::time::Instant::now();
    let gone = async {
        asked(&mut mailbox).await;
        world.state.with_mut(|s| s.detach(ClientId(1)));
    };
    let (result, ()) = tokio::join!(world.paste(LONG), gone);
    assert_eq!(code(result), ErrorCode::Unavailable);
    assert_eq!(started.elapsed(), Duration::ZERO, "waited for the deadline");

    // The asker's own disconnect drops its wait.
    let (_ctx, mut mailbox) = world.typist(1, true);
    tokio::select! {
        result = world.paste(LONG) => panic!("answered: {result:?}"),
        _ = asked(&mut mailbox) => {}
    }
    assert_eq!(world.pending(), 0);
}
