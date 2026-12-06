//! The recoverable-store consumer is reachable native UI, read-only evidence.
use super::{fixture::until, owned::start};
use phux_plugin::wire::PluginPanePlacement;
use phux_protocol::wire::frame::{CommandResult, ErrorCode, FrameKind};
use std::time::{Duration, Instant};

#[test]
fn native_diagnostics_lists_selects_and_never_borrows_recovery_evidence_as_authority() {
    let (_package, client, mut rt, request, _birth, path) =
        start(PluginPanePlacement::Split, false);
    let d = rt.state.plugins.dialogue.as_ref().unwrap();
    let courier = d.courier.as_ref().unwrap();
    let id = courier.receipt.id().to_owned();
    let operation = super::super::hex_id(d.creations[0].operation.as_bytes());
    let _ = crate::wire_fixture::outbound(&client);
    super::health::open(&mut rt);
    let deadline = Instant::now() + Duration::from_secs(5);
    let row = loop {
        let now = rt.clock + 0.016;
        rt.update(|d, tx| {
            d.poll(now, tx);
        });
        rt.frame(0.016);
        if let Some(key) = rt
            .elements()
            .into_iter()
            .find(|el| {
                el.role == "button" && el.label.as_ref().is_some_and(|label| label.contains(&id))
            })
            .and_then(|el| el.key)
        {
            break key;
        }
        assert!(
            Instant::now() < deadline,
            "native shared-receipt row was not observed"
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    rt.update(|_, tx| {
        tx.focus(row.clone(), true);
        tx.scroll_into_view(row.clone());
    });
    for _ in 0..20 {
        rt.frame(0.016);
    }
    let (x, y) = rt.find(&row).unwrap();
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.016);
    assert!(rt.find("extension-courier-details").is_some());
    let text = rt
        .elements()
        .into_iter()
        .filter_map(|el| el.text)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(text.contains(&operation));
    assert!(text.contains("diagnostic, not authority"));
    assert!(path.is_dir());
    assert!(
        !crate::wire_fixture::outbound(&client)
            .iter()
            .any(|frame| matches!(
                frame,
                FrameKind::SpawnResource { .. }
                    | FrameKind::Command {
                        command: phux_protocol::wire::frame::Command::ResourceCreate { .. }
                            | phux_protocol::wire::frame::Command::ResourceTerminate { .. }
                            | phux_protocol::wire::frame::Command::KillResource { .. },
                        ..
                    }
            )),
        "opening/selecting a recovered receipt must never trigger native RPC"
    );
    client
        .feed(FrameKind::CommandResult {
            request_id: request,
            result: CommandResult::Error {
                code: ErrorCode::InvalidCommand,
                message: "test host explicitly refused creation".into(),
            },
        })
        .unwrap();
    until(&mut rt, |d| {
        d.plugins.dialogue.is_none() && d.plugins.retiring.is_empty()
    });
    assert!(!path.exists());
}
