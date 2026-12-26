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
                resource: None,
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

/// `phux ask … && read x` asked before this client connected (a fresh launch,
/// a newly added host): the asked event is gone, yet the question's text and
/// choices still arrive, and answering it types into the waiting `read`.
#[test]
fn a_question_asked_before_connecting_arrives_with_its_text_and_takes_an_answer()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDir::new()?;
    let mut outcome = Ok(());
    let got = dir.path().join("reader's answer");
    run_local(async { outcome = asked_before_connecting(&got).await });
    outcome
}

const STAGING: &str = "Deploy the branch to staging?";
const PRODUCTION: &str = "Deploy the branch to production?";

fn asking_server(got: &std::path::Path) -> SpawnedServer {
    let mut command = phux_server_testkit::sh(&format!(
        "read x; printf %s \"$x\" > \"$1\"; {}",
        phux_server_testkit::hangup_proof_script()
    ));
    command.arg("sh");
    command.arg(got);
    SpawnedServer::seeded("main", command)
}

async fn asked_before_connecting(got: &std::path::Path) -> Result<(), Box<dyn std::error::Error>> {
    let live = asking_server(got);
    let writer = attached(&live, options()).await;
    let terminal = (writer.topology().ok_or("no topology")?.panes.first())
        .ok_or("no pane")?
        .terminal_id
        .clone();
    report_asked(&writer, &terminal, "q1", STAGING);
    asked_level(&writer, &terminal, true).await;
    writer.close();

    let reader = attached(&live, options()).await;
    expect_question(&reader, &terminal, "q1", STAGING).await;
    answer_no(&reader, &terminal, "q1", got).await;
    reader.close();
    live.stop().await;
    Ok(())
}

/// A client that already shows question A loses its link, A is replaced by B
/// while it is away (`phux ask` again), and it reconnects: the card shows B,
/// not the stale A, and answering B types into the waiting `read`.
#[test]
fn a_question_replaced_while_disconnected_arrives_on_reconnect_and_takes_an_answer()
-> Result<(), Box<dyn std::error::Error>> {
    reconnect_with_replacement(false)
}

#[test]
fn an_answer_lost_on_a_half_open_link_never_reaches_the_next_question()
-> Result<(), Box<dyn std::error::Error>> {
    reconnect_with_replacement(true)
}

fn reconnect_with_replacement(interrupt_answer: bool) -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDir::new()?;
    let mut outcome = Ok(());
    run_local(async {
        outcome = replaced_while_disconnected(&dir.path().join("got"), interrupt_answer).await;
    });
    outcome
}

fn report_asked(writer: &Client, terminal: &ResourceId, id: &str, question: &str) {
    let _ = writer.with_control(|control| {
        control.send_command(phux_protocol::wire::frame::Command::ReportAsked {
            terminal_id: terminal.clone(),
            id: id.into(),
            question: question.into(),
            suggestions: vec!["Yes".into(), "No".into()],
            elapsed_seconds: None,
            resource: None,
        })
    });
}

async fn expect_question(client: &Client, terminal: &ResourceId, id: &str, question: &str) {
    wait_for_event(client, "the question's text", |event| match event {
        Event::AgentAsked {
            terminal_id,
            question_id,
            text,
            suggestions,
            ..
        } if terminal_id == terminal => {
            assert_eq!(question_id, id);
            assert_eq!(text, question);
            assert_eq!(suggestions.as_slice(), ["Yes", "No"]);
            Some(())
        }
        _ => None,
    })
    .await;
}

async fn answer_no(reader: &Client, terminal: &ResourceId, id: &str, got: &std::path::Path) {
    reader.with_control(|control| control.apply_answer(terminal, id, "No"));
    wait_until("the answer typed into read", || {
        let first = std::fs::read_to_string(got).unwrap_or_default();
        assert_ne!(first, "Yes", "staging answer reached production");
        first == "No"
    })
    .await;
}

async fn replaced_while_disconnected(
    got: &std::path::Path,
    interrupt_answer: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let live = asking_server(got);
    let relay = live.tmp.path().join("relay.sock");
    drop(wait_for_socket(&live.socket, DEADLINE).await);
    let frozen_below = freezable_relay(live.socket.clone(), &relay);
    let writer = attached(&live, options()).await;
    let terminal = (writer.topology().ok_or("no topology")?.panes.first())
        .ok_or("no pane")?
        .terminal_id
        .clone();
    let mut quick = options();
    quick.connect.probe_timeout = Duration::from_secs(1);
    let reader = Runtime::connect(Target::uds(&relay), quick)?;
    wait_for_status(&reader, Status::Attached).await;

    report_asked(&writer, &terminal, "q1", STAGING);
    expect_question(&reader, &terminal, "q1", STAGING).await;

    // The reader's link goes dark; the question is replaced meanwhile.
    frozen_below.store(usize::MAX, Ordering::SeqCst);
    report_asked(&writer, &terminal, "q2", PRODUCTION);
    wait_for_event(&writer, "the replacement", |event| {
        matches!(event, Event::AgentAsked { question_id, .. } if question_id == "q2").then_some(())
    })
    .await;
    // The reader still sees staging. No probe or retry can reach the server
    // over this socket, so a retry would be the first write to the PTY.
    let attempted = interrupt_answer.then(|| reader.apply_answer(&terminal, "q1", "Yes"));
    frozen_below.store(1, Ordering::SeqCst);
    if attempted.is_none() {
        reader.resync();
    }

    expect_question(&reader, &terminal, "q2", PRODUCTION).await;
    if let Some(delivery) = attempted {
        // The reader cannot know whether Yes arrived. Use the independent
        // writer to answer q2 and check the very first line the PTY read.
        let fence = reader.with_control(|control| control.projection_fence(&terminal));
        answer_no(&writer, &terminal, "q2", got).await;
        assert_eq!(fence.map(|f| f.delivery_id), Some(delivery));
    } else {
        answer_no(&reader, &terminal, "q2", got).await;
    }
    reader.close();
    writer.close();
    live.stop().await;
    Ok(())
}
