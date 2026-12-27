//! Read live questions and submit or recover a structured response.

use schemars::JsonSchema;
use serde::Deserialize;

/// `phux_agent_questions`: one exact resource's questions.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct QuestionsRequest {
    /// Exact local @N or AUTHORITY/^RESOURCE.
    pub target: String,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{ScriptSpec, ScriptedServer};
    use phux_protocol::caps::ServerFeatureExtSet;
    use phux_protocol::wire::frame::FrameKind;
    use tokio::net::UnixListener;

    fn answer() -> RespondQuestion {
        RespondQuestion {
            operation_id: QuestionOperationId::new(u64::MAX).unwrap(),
            question: QuestionRef {
                authority: phux_protocol::ids::AuthorityId::new([1; 16]).unwrap(),
                conversation: phux_protocol::ids::ResourceKey::new([2; 16]).unwrap(),
                activation: "activation-A".into(),
                id: "callback-1".into(),
                revision: "1".repeat(64),
            },
            response: serde_json::json!({"option_id":"deny-once"}),
        }
    }

    async fn exchange_without_receipt(
        features: &[ServerFeatureExt],
    ) -> (Result<QuestionReceipt, ClientError>, Vec<FrameKind>) {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("question.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let spec = ScriptSpec::new().server_features_ext(ServerFeatureExtSet::with(features));
        let task =
            tokio::spawn(
                async move { ScriptedServer::accept_then_drop_reply(&listener, spec).await },
            );
        let result = respond(&socket, answer()).await;
        (result, task.await.unwrap())
    }

    #[tokio::test]
    async fn lost_reply_is_unknown_and_does_not_resubmit() {
        let (result, seen) = exchange_without_receipt(&[
            ServerFeatureExt::NativeAgent,
            ServerFeatureExt::CurrentQuestions,
        ])
        .await;
        let result = result.unwrap();
        assert_eq!(result.operation_id.get(), u64::MAX);
        assert_eq!(result.disposition, NativeDisposition::Unknown);
        assert_eq!(result.awaiting_dispatch, None);
        let requests: Vec<_> = seen
            .iter()
            .filter_map(|frame| match frame {
                FrameKind::Command {
                    command: Command::NativeAgent { request },
                    ..
                } => Some(request.request()),
                _ => None,
            })
            .collect();
        assert_eq!(
            requests,
            vec![&NativeRequest::RespondQuestion { answer: answer() }]
        );
    }

    #[tokio::test]
    async fn an_older_native_peer_does_not_get_an_answer_request() {
        let (result, seen) = exchange_without_receipt(&[ServerFeatureExt::NativeAgent]).await;
        assert!(matches!(
            result,
            Err(ClientError::Refused {
                code: ErrorCode::Unsupported,
                ..
            })
        ));
        assert!(
            !seen
                .iter()
                .any(|frame| matches!(frame, FrameKind::Command { .. }))
        );
    }
}
