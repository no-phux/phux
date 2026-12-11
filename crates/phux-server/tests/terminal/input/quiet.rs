//! `APPLY_INPUT.quiet_ms`: a send waits for the person typing in the pane.

use super::*;
use phux_protocol::wire::frame::ErrorCode;

const QUIET_MS: u32 = 300;

/// A line and its Enter, written only once the pane is quiet.
fn quiet_line(operation: u8, pane: &ResourceId, text: &str) -> Command {
    Command::ApplyInput {
        operation_id: InputOperationId::new([operation; 16]).expect("non-zero id"),
        terminal_id: pane.clone(),
        events: vec![
            InputEvent::Paste(PasteEvent {
                trust: PasteTrust::Trusted,
                data: text.as_bytes().to_vec(),
            }),
            InputEvent::Key(named_key(PhysicalKey::Enter)),
        ],
        quiet_ms: Some(QUIET_MS),
    }
}

const fn not_quiet(result: &CommandResult) -> bool {
    matches!(
        result,
        CommandResult::Error {
            code: ErrorCode::PreconditionFailed,
            ..
        }
    )
}

/// Nobody typing: the send goes at once. While keys keep arriving, and
/// while a typed line is left unsubmitted however long ago, every send is
/// refused with nothing written. After Enter and a quiet spell it lands whole.
#[test]
fn a_quiet_gated_send_waits_while_someone_types() {
    run_local(async {
        let (server, mut person) = seeded(CommandBuilder::new("/bin/cat")).await;
        let pane = attach(&mut person).await;
        let mut agent = server.connect().await;
        let mut echoed = Vec::new();

        let first = command(&mut agent, 1, quiet_line(1, &pane, "first")).await;
        assert_eq!(first, CommandResult::Ok, "an untouched pane is quiet");
        echoed.extend(expect_echo(&mut person, b"first", &[]).await);

        // A key every 100 ms, a send after each: none lands.
        for (i, (c, k)) in [
            ('x', PhysicalKey::X),
            ('y', PhysicalKey::Y),
            ('z', PhysicalKey::Z),
        ]
        .into_iter()
        .enumerate()
        {
            send_frame(&mut person, &key(&pane, c, k)).await;
            echoed.extend(expect_echo(&mut person, c.to_string().as_bytes(), &[]).await);
            let id = u8::try_from(i).unwrap() + 2;
            let result = command(&mut agent, u32::from(id), quiet_line(id, &pane, "nope")).await;
            assert!(not_quiet(&result), "sent while typing: {result:?}");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }

        // Quiet for longer than asked, but `xyz` is still unsubmitted.
        tokio::time::sleep(Duration::from_millis(u64::from(QUIET_MS) * 2)).await;
        let pending = command(&mut agent, 10, quiet_line(10, &pane, "nope")).await;
        assert!(not_quiet(&pending), "sent into a pending line: {pending:?}");

        // Enter submits it; the send still waits out the quiet spell.
        send_frame(&mut person, &enter(&pane)).await;
        echoed.extend(expect_echo(&mut person, b"xyz\r\n", &[]).await);
        let fresh = command(&mut agent, 11, quiet_line(11, &pane, "nope")).await;
        assert!(not_quiet(&fresh), "sent right after Enter: {fresh:?}");

        tokio::time::sleep(Duration::from_millis(u64::from(QUIET_MS) * 2)).await;
        let second = command(&mut agent, 12, quiet_line(12, &pane, "second")).await;
        assert_eq!(second, CommandResult::Ok);
        echoed.extend(expect_echo(&mut person, b"second", &[]).await);
        assert!(
            !echoed.windows(4).any(|w| w == b"nope"),
            "a refused send reached the pane: {:?}",
            String::from_utf8_lossy(&echoed)
        );

        drop((person, agent));
        server.stop().await;
    });
}
