use phux_core::process::TerminalProcessState;
use phux_protocol::wire::frame::{CommandResult, ErrorCode};
use tokio_util::sync::CancellationToken;

use super::handle_report_asked;
use crate::runtime::apps::terminal::test_support::stub_terminal;
use crate::runtime::test_support::local;
use crate::state::SharedState;

/// The program ends between the first look and the record, so nobody would
/// ever take the question back.
#[tokio::test(flavor = "current_thread")]
async fn a_question_is_taken_back_when_its_program_ends_meanwhile()
-> Result<(), Box<dyn std::error::Error>> {
    local(async {
        for (ends_after, stays) in [(0, false), (1, false), (2, true)] {
            let state = SharedState::new();
            let (handle, mut stub) = stub_terminal();
            let (pane, wire) = state.with_mut(|s| {
                let (_, pane) = s.seed_session("main");
                let wire = s.register_resource_handle(pane, handle, CancellationToken::new());
                (pane, wire)
            });
            let wire = wire?;
            let asks = async {
                let question = "Deploy?".to_owned();
                let id = "q1".to_owned();
                handle_report_asked(&state, &wire, id, question, Vec::new(), None, None).await
            };
            let answers = async {
                let mut looks = 0;
                while let Some(look) = stub.process.recv().await {
                    let at_prompt = looks >= ends_after;
                    looks += 1;
                    let _ = look.reply.send(TerminalProcessState {
                        at_prompt,
                        ..TerminalProcessState::default()
                    });
                }
            };
            let said = tokio::select! {
                said = asks => said,
                () = answers => unreachable!("the pane is still there"),
            };
            let refused = matches!(
                said,
                CommandResult::Error {
                    code: ErrorCode::InvalidCommand,
                    ..
                }
            );
            assert_eq!(refused, !stays, "{ends_after}: {said:?}");
            assert_eq!(
                state.with(|s| s.agent_is_asked(pane)),
                stays,
                "{ends_after}"
            );
        }
        Ok(())
    })
    .await
}
