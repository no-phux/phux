//! Level reads only: no terminal capture, keys, or question reconstruction.

use std::path::Path;

use phux_client::agent_meta::{AgentMetaState, AgentRecord, RESOURCE_ASKED_KEY};
use phux_client::attach::connection::Connection;
use phux_client::native_agent::questions;
use phux_client::{agent_record, resource, selector};
use phux_protocol::native_agent::questions::{
    CurrentQuestion, QuestionRef, QuestionTarget, RespondQuestion,
};
use phux_protocol::native_agent::{NativeDisposition, NativeQuestion};
use phux_protocol::wire::frame::{ResourceLifecycle, Scope};
use phux_protocol::wire::info::{ResourceInfo, SessionSnapshot};
use phux_work::decision::{Act, Action, Decision, Payload, Provenance, State};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use super::{Live, Route, capability, message, row};

fn candidate(r: &ResourceInfo) -> bool {
    r.id.is_local()
        && r.lifecycle != ResourceLifecycle::Exited
        && (resource::is_terminal(r) || resource::is_agent_session(r))
}

pub(super) async fn collect(conn: &mut Connection, rows: &mut Vec<Live>) -> Result<(), String> {
    let (snapshot, degradation) = phux_client::state::get_state_on(conn)
        .await
        .map_err(message)?
        .into_parts();
    let resources: Vec<_> = snapshot.resources.iter().filter(|r| candidate(r)).collect();
    let ids: Vec<_> = resources.iter().map(|r| &r.id).collect();
    let (records, metadata) = agent_record::get_records(conn, &ids, 1)
        .await
        .map_err(message)?;
    let reads = ids
        .iter()
        .map(|id| (Scope::Resource((*id).clone()), RESOURCE_ASKED_KEY.into()))
        .collect();
    let (flags, _) = conn
        .request_metadata_many(1, reads)
        .await
        .map_err(message)?
        .into_parts();
    let mut partial = !degradation.and(metadata).is_complete();
    for ((resource, record), flag) in resources.into_iter().zip(records).zip(flags) {
        let (Ok(record), Ok(flag)) = (record, flag) else {
            partial = true;
            continue;
        };
        let blocked = record
            .as_ref()
            .is_some_and(|r| r.state == AgentMetaState::Blocked);
        if blocked || flag.is_some() || resource.agent.is_some() {
            let origin = provenance(&snapshot, resource, record.as_ref());
            observe(conn, resource, origin, record.as_ref(), rows).await?;
        }
    }
    if partial {
        return Err("incomplete pane metadata".into());
    }
    Ok(())
}

fn provenance(
    snapshot: &SessionSnapshot,
    resource: &ResourceInfo,
    record: Option<&AgentRecord>,
) -> Provenance {
    let pane = resource
        .parent
        .as_ref()
        .filter(|_| resource.agent.is_some())
        .unwrap_or(&resource.id);
    let session = resource::session_of(snapshot, pane)
        .and_then(|id| snapshot.sessions.iter().find(|session| session.id == id));
    Provenance {
        host: "local".into(),
        pane: Some(selector::format_terminal_id(pane)),
        session: session.map(|s| s.name.clone()),
        harness: resource
            .agent
            .as_ref()
            .map(|agent| agent.provider.clone())
            .or_else(|| record.and_then(|r| r.kind.clone())),
        // An asynchronously reported cwd is neither a worktree nor
        // evidence that a different agent owns the question.
        worktree: None,
    }
}

async fn observe(
    conn: &mut Connection,
    resource: &ResourceInfo,
    origin: Provenance,
    record: Option<&AgentRecord>,
    rows: &mut Vec<Live>,
) -> Result<(), String> {
    let target = QuestionTarget::Handle {
        resource: resource.id.clone(),
    };
    let current = questions::current_over(conn, target)
        .await
        .map_err(message)?;
    let key = hex::encode(Sha256::digest(
        serde_json::to_vec(&(&current, record)).map_err(message)?,
    ));
    if record.is_some_and(|r| r.state == AgentMetaState::Blocked)
        && current.questions.is_empty()
        && matches!(
            current.context,
            phux_protocol::native_agent::questions::QuestionContext::Pty
        )
    {
        rows.push(observation(&key, "Waiting for input".into(), origin));
        return Ok(());
    }
    for question in current.questions {
        match question {
            CurrentQuestion::PtyEvidence { question, .. } => {
                rows.push(observation(&key, question, origin.clone()));
            }
            CurrentQuestion::Provider {
                reference,
                question,
                response_supported,
                response_reserved,
            } => {
                rows.push(provider(
                    reference,
                    &question,
                    origin.clone(),
                    response_supported && !response_reserved,
                )?);
            }
        }
    }
    Ok(())
}

fn observation(key: &str, prompt: String, origin: Provenance) -> Live {
    let mut item = row(
        format!("live:wait:{key}"),
        prompt.clone(),
        Payload::FreeText { prompt },
        150,
        0,
    );
    item.provenance = origin;
    Live {
        item,
        route: Route::Observe,
    }
}

fn provider(
    reference: QuestionRef,
    question: &NativeQuestion,
    origin: Provenance,
    actionable: bool,
) -> Result<Live, String> {
    // The reference includes authority, conversation, activation, callback
    // id and exact question fingerprint. Never retarget a stale list entry.
    let digest = hex::encode(Sha256::digest(
        serde_json::to_vec(&reference).map_err(message)?,
    ));
    let title = format!("{} {}", question.title, question.message);
    let mut item = row(
        format!("live:question:{digest}"),
        title,
        Payload::FreeText {
            prompt: question.message.clone(),
        },
        190,
        0,
    );
    item.provenance = origin;
    let options = if actionable {
        offer(&mut item, question)
    } else {
        vec![]
    };
    Ok(Live {
        item,
        route: Route::Provider(reference, options),
    })
}

fn offer(item: &mut Decision, question: &NativeQuestion) -> Vec<Value> {
    let choices: Vec<_> = match question.kind.as_str() {
        "input" | "editor" => {
            item.actions
                .push(capability(Action::Answer, "question.respond"));
            return vec![];
        }
        "confirm" => vec![
            ("Yes".into(), json!({"confirmed":true})),
            ("No".into(), json!({"confirmed":false})),
        ],
        "permission" | "select" => question
            .options
            .iter()
            .enumerate()
            .map(|(index, option)| {
                let mut label = format!("{}. {}", index + 1, option.label);
                if let Some(detail) = &option.description {
                    label.push_str(": ");
                    label.push_str(detail);
                }
                (label, json!({"option_id":option.id}))
            })
            .collect(),
        _ => return vec![],
    };
    if choices.is_empty() {
        return vec![];
    }
    let (choices, responses) = choices.into_iter().unzip();
    item.payload = Payload::Choice { choices };
    item.actions
        .push(capability(Action::Choose, "question.respond"));
    responses
}

fn response(payload: &Payload, options: &[Value], act: &Act) -> Result<Value, String> {
    let value = act.value.as_ref().ok_or("answer required")?;
    match (payload, act.action) {
        (Payload::FreeText { .. }, Action::Answer) => Ok(json!({"text":value})),
        (Payload::Choice { choices }, Action::Choose) => choices
            .iter()
            .position(|label| label == value)
            .and_then(|index| options.get(index))
            .cloned()
            .ok_or_else(|| "choice not offered".into()),
        _ => Err("unsupported response".into()),
    }
}

#[cfg(test)]
#[test]
fn duplicate_labels_keep_distinct_provider_ids() -> Result<(), String> {
    let question: NativeQuestion = serde_json::from_value(json!({
        "id":"q", "kind":"permission", "title":"Review", "message":"Continue?",
        "questions":[], "fields":null,
        "options":[{"id":"once","label":"Allow"},{"id":"always","label":"Allow"}]
    }))
    .map_err(message)?;
    let mut live = observation("key", "Continue?".into(), Provenance::default());
    assert!(live.item.actions.is_empty());
    let options = offer(&mut live.item, &question);
    let mut act = Act {
        id: live.item.id.clone(),
        expected_revision: 1,
        request_id: "choice".into(),
        action: Action::Choose,
        value: Some("Allow".into()),
    };
    assert!(response(&live.item.payload, &options, &act).is_err());
    act.value = Some("1. Allow".into());
    let answer = response(&live.item.payload, &options, &act)?;
    assert_eq!(answer, json!({"option_id":"once"}));
    phux_protocol::native_agent::validate_answer(&question, &answer).map_err(message)
}

pub(super) async fn answer(
    path: &Path,
    question: QuestionRef,
    options: &[Value],
    item: &Decision,
    act: &Act,
) -> Result<State, String> {
    let response = response(&item.payload, options, act)?;
    let digest = Sha256::digest(serde_json::to_vec(&(&act.id, &act.request_id)).map_err(message)?);
    let operation_id = phux_protocol::native_agent::questions::QuestionOperationId::new(
        u64::from_be_bytes(digest[..8].try_into().map_err(message)?),
    )
    .ok_or("invalid operation identity")?;
    let answer = RespondQuestion {
        operation_id,
        question: question.clone(),
        response,
    };
    let receipt = questions::respond(path, answer).await.map_err(message)?;
    match receipt.disposition {
        NativeDisposition::Admitted | NativeDisposition::Completed => Ok(State::Resolved),
        NativeDisposition::Queued => Ok(State::InProgress),
        NativeDisposition::Refused => Err("provider refused response".into()),
        NativeDisposition::Unknown => Err(format!(
            "delivery unknown; do not resend; query the original receipt: {}",
            json!({"question":question, "operation_id":operation_id})
        )),
    }
}
