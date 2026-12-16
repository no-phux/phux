use super::*;
use phux_protocol::wire::frame::{RESOURCE_AGENT_KEY, Scope};

async fn declaration(client: &Client, terminal: &ResourceId, value: Option<&[u8]>) {
    wait_for_event(client, "agent declaration", |event| match event {
        Event::AgentMetadata {
            terminal_id,
            value: observed,
        } if terminal_id == terminal && observed.as_deref() == value => Some(()),
        _ => None,
    })
    .await;
}

#[test]
fn browsing_discovers_agent_metadata_recovers_on_reconnect_and_hears_retraction() {
    run_local(async {
        let live = SpawnedServer::builder().session("main").start();
        let writer = attached(&live, options()).await;
        let terminal = writer.topology().unwrap().panes[0].terminal_id.clone();
        declaration(&writer, &terminal, None).await;
        let record = br#"{"name":"roster-test","state":"working"}"#;
        writer.with_control(|control| {
            control.set_metadata(
                Scope::Resource(terminal.clone()),
                RESOURCE_AGENT_KEY.into(),
                record.to_vec(),
            )
        });
        declaration(&writer, &terminal, Some(record)).await;

        let mut browsing = options();
        browsing.control.attach = None;
        let reader = Runtime::connect(Target::uds(&live.socket), browsing).unwrap();
        declaration(&reader, &terminal, Some(record)).await;
        reader.resync();
        declaration(&reader, &terminal, Some(record)).await;
        writer.with_control(|control| {
            let request_id = control.next_request_id();
            control.queue_frame(&FrameKind::DeleteMetadata {
                request_id,
                scope: Scope::Resource(terminal.clone()),
                key: RESOURCE_AGENT_KEY.into(),
            });
        });
        declaration(&reader, &terminal, None).await;
        reader.close();
        writer.close();
        live.stop().await;
    });
}

async fn asked_level(client: &Client, terminal: &ResourceId, level: bool) {
    wait_for_event(client, "asked level", |event| match event {
        Event::AgentAskedState { terminal_id, asked }
            if terminal_id == terminal && *asked == level =>
        {
            Some(())
        }
        _ => None,
    })
    .await;
}

#[test]
fn a_question_missed_before_connecting_is_recovered_from_the_asked_flag() {
    run_local(async {
        let live = SpawnedServer::builder().session("main").start();
        let writer = attached(&live, options()).await;
        let terminal = writer.topology().unwrap().panes[0].terminal_id.clone();
        asked_level(&writer, &terminal, false).await;
        let _ = writer.with_control(|control| {
            control.send_command(phux_protocol::wire::frame::Command::ReportAsked {
                terminal_id: terminal.clone(),
                id: "q1".into(),
                question: "Proceed?".into(),
                suggestions: Vec::new(),
                elapsed_seconds: None,
            })
        });
        asked_level(&writer, &terminal, true).await;

        // This client never saw the `asked` edge; the level still says so,
        // and says so again after a reconnect.
        let mut browsing = options();
        browsing.control.attach = None;
        let reader = Runtime::connect(Target::uds(&live.socket), browsing).unwrap();
        asked_level(&reader, &terminal, true).await;
        reader.resync();
        asked_level(&reader, &terminal, true).await;
        reader.close();
        writer.close();
        live.stop().await;
    });
}
