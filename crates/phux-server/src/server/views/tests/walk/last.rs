//! The last that a creator says of a block, and its end right after that.

use phux_core::block::{Opaque, Outcome};

use super::*;

/// The server takes both before it tells anyone of either.
#[tokio::test(start_paused = true)]
async fn what_is_said_right_before_the_end_is_told() -> Tested {
    let play = Play::new()?;
    let (out, mut written) = Out::new();
    let mut client = a_client(3, out);
    client.wants.every_session = true;
    let event = Report::BlockEvent {
        name: Tag::new("moved")?,
        body: Opaque {
            format: "test.none/1".into(),
            bytes: Bytes::new(),
        },
    };
    let outcome = Outcome::Exited { code: 0 }.into();
    let creator = play.creator;
    play.host.with(|server, now| {
        server.clients.insert(client.id, client);
        for report in [event, Report::BlockEnded { outcome }] {
            let said = Reported {
                at: play.at,
                report,
            };
            let said = ToCore::Reported(said);
            server.registry.hear(creator, said, 0, now);
        }
    });
    let mut bytes = BytesMut::new();
    while written.pull(&mut bytes) {}
    let mut told = Vec::new();
    while let Some(frame) = split_frame(&mut bytes)? {
        let message = wire::FromServer::decode(&frame.freeze())?;
        if let wire::FromServer::Client(ToClient::EventSent(sent)) = message {
            told.extend(sent.event.change.known().cloned());
        }
    }
    let at = |is: fn(&wire::Change) -> bool| told.iter().position(is);
    let said = at(|change| matches!(change, wire::Change::Custom { .. }));
    let gone = at(|change| matches!(change, wire::Change::BlockGone { .. }));
    assert!(said.is_some() && said < gone, "{told:?}");
    Ok(())
}
