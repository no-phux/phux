//! Wire-level regression tests proving human async native integration commands
//! (`ListIntegrations` and `LaunchIntegration`) route detached so slow host
//! resolution never starves control-stream `PING`/`PONG` liveness probes, while
//! preserving policy guards, post-yield rechecks, cancellation, and strict
//! inline ordering for all other `NativeRequest` variants.

mod wire_loop;

use super::{Route, route};
use crate::auth::ConnectionIdentity;
use crate::policy::testing::FnPolicy;
use crate::policy::{Admission, ConnectionGrant};
use crate::runtime::commands::native_agent::tests::integration_test_hooks;
use crate::runtime::test_support::{
    Connection, alpha_world, connect_as, local, owner_peer, spawn_connection, spawn_input_lane,
};
use phux_protocol::ids::{
    AuthorityId, OperationId, ResourceId as WireResourceId, ResourceKey, Revision, SessionKey,
};
use phux_protocol::native_agent::questions::{
    QuestionOperationId, QuestionRef, QuestionTarget, RespondQuestion,
};
use phux_protocol::native_agent::relaunch::RelaunchApproval;
use phux_protocol::native_agent::{
    NativeCommand, NativeCommandResult, NativeDisposition, NativeIntegrationCatalog, NativeIntent,
    NativeRequest, NativeRequestPayload, NativeState, NativeUpdate, SpawnNativeAgent,
};
use phux_protocol::policy::TransportType;
use phux_protocol::scope::{ScopeGrammarError, ScopeGrant, TerminalScopeSet};
use phux_protocol::wire::frame::{Command, CommandResult, CommandValue, ErrorCode};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio_util::sync::CancellationToken;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn native_cmd(request: NativeRequest) -> TestResult<Command> {
    Ok(Command::NativeAgent {
        request: NativeRequestPayload::new(request)?,
    })
}

fn alpha_session_key(state: &crate::state::SharedState) -> TestResult<SessionKey> {
    state.with(|s| {
        let session = s
            .sessions()
            .find_by_name("alpha")
            .ok_or("missing alpha session")?;
        let key = s
            .registry()
            .session_key(session)
            .ok_or("missing alpha session key")?;
        crate::org_wire::session_key(key).ok_or_else(|| "invalid wire session key".into())
    })
}

fn sample_spawn_spec(cwd: &str) -> SpawnNativeAgent {
    SpawnNativeAgent {
        session: "alpha".into(),
        backend: "acp".into(),
        provider: "opencode".into(),
        command: vec!["provider-never-executed".into()],
        cwd: Some(cwd.into()),
        env: BTreeMap::new(),
        native_id: None,
        guardian: None,
        guardian_key: None,
        guardian_expected: None,
    }
}

fn owner_policy() -> Arc<FnPolicy> {
    Arc::new(FnPolicy::new(|_, _| Ok(ConnectionGrant::owner())))
}

fn owner_identity() -> ConnectionIdentity {
    ConnectionIdentity::from(owner_peer())
}

fn open_owner_connection(
    state: &crate::state::SharedState,
    root: &CancellationToken,
    eof_on_close: bool,
) -> Connection {
    let client = state.with_mut(|s| {
        let id = s.clients_mut().new_client_id();
        s.clients_mut()
            .set_connection_identity(id, owner_identity());
        s.set_connection_grant(id, ConnectionGrant::owner());
        id
    });
    spawn_connection(
        state,
        client,
        TransportType::UnixSocket,
        root,
        None,
        eof_on_close,
    )
}

fn human_native_requests(agent: &WireResourceId) -> TestResult<Vec<NativeRequest>> {
    let session = SessionKey::new([0x11; 16]).ok_or("invalid session key")?;
    let operation = OperationId::new([0x22; 16]).ok_or("invalid operation id")?;
    let resource = ResourceKey::new([0x33; 16]).ok_or("invalid resource key")?;
    let authority = AuthorityId::new([0x44; 16]).ok_or("invalid authority id")?;
    let question = QuestionRef {
        authority,
        conversation: resource,
        activation: "act-1".into(),
        id: "q-1".into(),
        revision: "a".repeat(64),
    };
    let question_op = QuestionOperationId::new(1).ok_or("invalid question op")?;

    Ok(vec![
        NativeRequest::ListIntegrations {},
        NativeRequest::LaunchIntegration {
            integration: "opencode".into(),
            session,
            cwd: "/".into(),
        },
        NativeRequest::PrepareRelaunch {
            operation,
            resource,
            expected: Revision::new(1),
        },
        NativeRequest::ApproveRelaunch {
            approval: RelaunchApproval {
                instance: [1; 16],
                operation,
                resource,
                expected: Revision::new(1),
                activation: serde_json::Value::Null,
                recipe: serde_json::json!({"terminal":{"argv":["sh"]}}),
                execution: serde_json::json!({"terminal":{"argv":["sh"]}}),
            },
        },
        NativeRequest::CurrentQuestions {
            target: QuestionTarget::Handle {
                resource: agent.clone(),
            },
        },
        NativeRequest::RespondQuestion {
            answer: RespondQuestion {
                operation_id: question_op,
                question: question.clone(),
                response: serde_json::json!({"confirmed": true}),
            },
        },
        NativeRequest::QuestionReceipt {
            question,
            operation_id: question_op,
        },
        NativeRequest::Spawn {
            spec: sample_spawn_spec("/"),
        },
        NativeRequest::Command {
            agent_session_id: agent.clone(),
            command: NativeCommand {
                operation_id: 1,
                activation: "act-1".into(),
                intent: NativeIntent::Prompt { text: "hi".into() },
            },
        },
    ])
}

fn guardian_native_requests(agent: &WireResourceId) -> Vec<NativeRequest> {
    vec![
        NativeRequest::Register {
            agent_session_id: agent.clone(),
            activation: "act-1".into(),
            binding_proof: "proof".into(),
        },
        NativeRequest::Receive {
            agent_session_id: agent.clone(),
            activation: "act-1".into(),
            binding_proof: "proof".into(),
            generation: 1,
        },
        NativeRequest::Complete {
            agent_session_id: agent.clone(),
            activation: "act-1".into(),
            binding_proof: "proof".into(),
            generation: 1,
            result: NativeCommandResult {
                operation_id: 1,
                disposition: NativeDisposition::Completed,
                detail: None,
            },
        },
        NativeRequest::Publish {
            agent_session_id: agent.clone(),
            activation: "act-1".into(),
            binding_proof: "proof".into(),
            generation: 1,
            publication_id: 1,
            update: NativeUpdate::State {
                state: NativeState::Working,
                turn_id: None,
            },
        },
        NativeRequest::Close {
            agent_session_id: agent.clone(),
            activation: "act-1".into(),
            binding_proof: "proof".into(),
            generation: 1,
        },
    ]
}

fn all_native_requests() -> TestResult<Vec<NativeRequest>> {
    let agent = WireResourceId::local(7);
    let mut requests = human_native_requests(&agent)?;
    requests.extend(guardian_native_requests(&agent));
    Ok(requests)
}

#[test]
fn only_human_async_native_integration_requests_route_detached() -> TestResult {
    let running = spawn_input_lane(crate::state::SharedState::new())?;
    for request in all_native_requests()? {
        // Exhaustive classification so new NativeRequest variants cannot silently drift.
        let expected = match &request {
            NativeRequest::ListIntegrations {} | NativeRequest::LaunchIntegration { .. } => {
                Route::Detached
            }
            NativeRequest::PrepareRelaunch { .. }
            | NativeRequest::ApproveRelaunch { .. }
            | NativeRequest::CurrentQuestions { .. }
            | NativeRequest::RespondQuestion { .. }
            | NativeRequest::QuestionReceipt { .. }
            | NativeRequest::Spawn { .. }
            | NativeRequest::Command { .. }
            | NativeRequest::Register { .. }
            | NativeRequest::Receive { .. }
            | NativeRequest::Complete { .. }
            | NativeRequest::Publish { .. }
            | NativeRequest::Close { .. } => Route::Handler,
        };
        let cmd = native_cmd(request)?;
        for lane in [None, Some(running.handle())] {
            assert_eq!(route(&cmd, lane.as_ref()), expected, "{cmd:?}");
        }
    }
    Ok(())
}

#[tokio::test(flavor = "current_thread")]
async fn detached_native_integration_requests_cannot_be_held_under_any_valid_scope() -> TestResult {
    local(async {
        // Scope grammar restricts `?input` to control selectors only, never sessions or global.
        assert_eq!(
            ScopeGrant::parse("create,bind,?input@global"),
            Err(ScopeGrammarError::UnholdableVerb)
        );
        assert_eq!(
            ScopeGrant::parse("?inventory@global"),
            Err(ScopeGrammarError::UnholdableVerb)
        );

        let root = CancellationToken::new();
        let (state, _, _) = alpha_world(owner_policy(), &root);
        let session = alpha_session_key(&state)?;
        let scopes =
            TerminalScopeSet::parse_all(&["inventory,create,bind,input@global", "?input@display"])
                .map_err(|err| format!("valid scoped grant: {err:?}"))?;
        let grant = ConnectionGrant::scoped(scopes, Some("scoped-human".to_owned()))?;
        let client = state.with_mut(|s| {
            let id = s.clients_mut().new_client_id();
            s.clients_mut()
                .set_connection_identity(id, owner_identity());
            s.set_connection_grant(id, grant);
            id
        });

        for cmd in [
            native_cmd(NativeRequest::ListIntegrations {})?,
            native_cmd(NativeRequest::LaunchIntegration {
                integration: "opencode".into(),
                session,
                cwd: "/".into(),
            })?,
        ] {
            let admission = state.with(|s| crate::policy::authorize_command(s, client, &cmd));
            assert_eq!(admission, Ok(Admission::Run), "{cmd:?}");
        }
        root.cancel();
        Ok(())
    })
    .await
}

#[tokio::test(flavor = "current_thread")]
async fn dispatch_guard_refuses_unauthorized_native_integration_before_detaching() -> TestResult {
    local(async {
        let root = CancellationToken::new();
        let (state, _, _) = alpha_world(owner_policy(), &root);
        let session = alpha_session_key(&state)?;
        let entered = Arc::new(AtomicBool::new(false));
        let entered_flag = Arc::clone(&entered);

        let _hook = integration_test_hooks::override_launch(move |_integration, _cwd| {
            entered_flag.store(true, Ordering::SeqCst);
            Err(CommandResult::error(
                ErrorCode::InternalError,
                "hook must never run for refused viewer",
            ))
        })
        .await?;

        // Viewer attached to alpha: dispatch_guard must refuse LaunchIntegration before detaching.
        let conn = connect_as(&state, &root, owner_identity());
        state.with_mut(|s| s.set_connection_grant(conn.client, ConnectionGrant::owner()));
        conn.hello().await;
        conn.attach(1).await;
        state.with_mut(|s| s.set_attached_viewer(conn.client, true));

        let reply = conn
            .command(
                5,
                native_cmd(NativeRequest::LaunchIntegration {
                    integration: "opencode".into(),
                    session,
                    cwd: "/".into(),
                })?,
            )
            .await;
        assert!(
            matches!(
                reply,
                CommandResult::Error {
                    code: ErrorCode::PermissionDenied,
                    ..
                }
            ),
            "expected PermissionDenied for viewer launch, got {reply:?}"
        );
        assert!(
            !entered.load(Ordering::SeqCst),
            "refused LaunchIntegration must never enter detached resolver"
        );

        conn.finish().await;
        root.cancel();
        Ok(())
    })
    .await
}

#[tokio::test(flavor = "current_thread")]
async fn detached_native_requests_respect_global_64_task_bound() -> TestResult {
    local(async {
        let root = CancellationToken::new();
        let (state, _, _) = alpha_world(owner_policy(), &root);
        let private_pool = Arc::new(tokio::sync::Semaphore::new(64));
        state.with_mut(|s| {
            s.config_mut().detached_command_slots = Some(Arc::clone(&private_pool));
        });
        let session = alpha_session_key(&state)?;
        let entered = Arc::new(AtomicBool::new(false));
        let entered_flag = Arc::clone(&entered);

        let _hook = integration_test_hooks::override_list(move || {
            entered_flag.store(true, Ordering::SeqCst);
            Ok(NativeIntegrationCatalog {
                integrations: Vec::new(),
            })
        })
        .await?;

        let conn = open_owner_connection(&state, &root, false);
        conn.hello().await;

        let permits = private_pool.clone().try_acquire_many_owned(64)?;

        let list_reply = conn
            .command(6, native_cmd(NativeRequest::ListIntegrations {})?)
            .await;
        assert!(
            matches!(
                list_reply,
                CommandResult::Error {
                    code: ErrorCode::ResourceExhausted,
                    ..
                }
            ),
            "expected ResourceExhausted for saturated ListIntegrations, got {list_reply:?}"
        );

        let launch_reply = conn
            .command(
                7,
                native_cmd(NativeRequest::LaunchIntegration {
                    integration: "opencode".into(),
                    session,
                    cwd: "/".into(),
                })?,
            )
            .await;
        assert!(
            matches!(
                launch_reply,
                CommandResult::Error {
                    code: ErrorCode::ResourceExhausted,
                    ..
                }
            ),
            "expected ResourceExhausted for saturated LaunchIntegration, got {launch_reply:?}"
        );
        assert!(!entered.load(Ordering::SeqCst));

        // Positive isolation control: an unrelated default state (using the
        // production process-global pool) stays completely unaffected while
        // this fixture's private pool is saturated.
        let (other_state, _, _) = alpha_world(owner_policy(), &root);
        let other_conn = open_owner_connection(&other_state, &root, false);
        other_conn.hello().await;
        let other_reply = other_conn
            .command(8, native_cmd(NativeRequest::ListIntegrations {})?)
            .await;
        assert!(
            matches!(other_reply, CommandResult::OkWith(CommandValue::Json(_))),
            "unrelated default state must not be starved by a fixture-private pool: {other_reply:?}"
        );
        assert!(entered.load(Ordering::SeqCst));

        drop(permits);
        other_conn.finish().await;
        conn.finish().await;
        root.cancel();
        Ok(())
    })
    .await
}
