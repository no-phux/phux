//! `phux ask --surface`: a reported question may name a document for the
//! person to open, and only a live document on this server.

use phux_protocol::ids::ResourceId;
use phux_protocol::native_agent::questions::{CurrentQuestion, CurrentQuestions, QuestionTarget};
use phux_protocol::native_agent::{NativeRequest, NativeRequestPayload};
use phux_protocol::wire::frame::{Command, CommandResult, CommandValue, ErrorCode, SpawnResource};
use phux_server_testkit::{assert_command_error, command};

use crate::common::{demo_parent, spawn_kind};

fn ask(pane: &ResourceId, surface: ResourceId) -> Command {
    Command::ReportAsked {
        terminal_id: pane.clone(),
        id: "sign-in".to_owned(),
        question: "Sign in to GitHub on this screen, then tap Done".to_owned(),
        suggestions: vec!["Done".to_owned()],
        elapsed_seconds: None,
        resource: Some(surface),
    }
}

#[test]
fn an_ask_names_a_live_document_and_nothing_else() {
    phux_server_testkit::run_local(async {
        let (server, mut owner, pane) = demo_parent().await;
        let surface = spawn_kind(
            &mut owner,
            2,
            SpawnResource::pixel_surface(pane.clone(), "Safari"),
        )
        .await;

        // A Terminal is not a screen to open, and a gone id is nothing.
        let refused = command(&mut owner, 3, ask(&pane, pane.clone())).await;
        assert_command_error(&refused, ErrorCode::InvalidCommand);
        let refused = command(&mut owner, 4, ask(&pane, ResourceId::local(9_999))).await;
        assert_command_error(&refused, ErrorCode::InvalidCommand);

        let taken = command(&mut owner, 5, ask(&pane, surface.clone())).await;
        assert_eq!(taken, CommandResult::Ok);

        // A client that comes later reads it with the question.
        let target = QuestionTarget::Handle {
            resource: pane.clone(),
        };
        let Ok(request) = NativeRequestPayload::new(NativeRequest::CurrentQuestions { target })
        else {
            panic!("a question read encodes");
        };
        let read = command(&mut owner, 6, Command::NativeAgent { request }).await;
        let CommandResult::OkWith(CommandValue::Json(json)) = read else {
            panic!("question read failed: {read:?}");
        };
        let Ok(current) = serde_json::from_str::<CurrentQuestions>(&json) else {
            panic!("question read parses: {json}");
        };
        assert!(
            matches!(
                current.questions.as_slice(),
                [CurrentQuestion::PtyEvidence { resource: Some(named), .. }] if *named == surface
            ),
            "{current:?}"
        );

        drop(owner);
        server.stop().await;
    });
}
