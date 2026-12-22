//! Compose the keeper's durable queue with the server's live suspensions.
//! A live row is a read model. Its action always re-reads the owner first.

use std::path::Path;

use phux_client::approvals::{self, Approval};
use phux_client::attach::connection::Dial;
use phux_protocol::ids::ApprovalId;
use phux_protocol::native_agent::questions::QuestionRef;
use phux_work::decision::{Act, Action, Capability, Decision, Payload, Provenance, State};
use serde_json::{Value, json};

mod questions;
#[cfg(test)]
mod tests;

/// Revalidate on the actual viewer connection: a replacement daemon may
/// reuse a pane number between a list read and the native attach.
pub(super) async fn verify_drill(
    conn: &mut phux_client::attach::connection::Connection,
    selected: &Decision,
) -> Result<(), String> {
    let mut rows = Vec::new();
    questions::collect(conn, &mut rows).await?;
    if !rows.iter().any(|live| &live.item == selected) {
        return Err("Decision changed; review before opening".into());
    }
    Ok(())
}

struct Live {
    item: Decision,
    route: Route,
}

enum Route {
    Observe,
    Hold(Box<Approval>),
    Provider(QuestionRef, Vec<Value>),
}

fn capability(action: Action, need: &str) -> Capability {
    Capability {
        action,
        needs: vec![need.into()],
        fails: vec!["stale".into(), "refused".into(), "unknown".into()],
    }
}

fn row(id: String, title: String, payload: Payload, urgency: u8, created: u64) -> Decision {
    Decision {
        source: id.clone(),
        id,
        source_revision: 1,
        revision: 1,
        state: State::NeedsYou,
        title,
        payload,
        artifacts: vec![],
        urgency,
        provenance: Provenance {
            host: "local".into(),
            ..Provenance::default()
        },
        actions: vec![],
        created_at_ms: created,
        updated_at_ms: created,
        value: None,
    }
}

fn hold(record: Approval) -> Live {
    let mut item = row(
        format!("live:approval:{}", record.id),
        approvals::held_words(&record).line(),
        Payload::Approval {
            approval_id: record.id.clone(),
        },
        220,
        record.requested_at_ms,
    );
    if record.credential.is_none() {
        item.actions
            .push(capability(Action::Approve, "approval.decide"));
    }
    item.actions
        .push(capability(Action::Deny, "approval.decide"));
    Live {
        item,
        route: Route::Hold(Box::new(record)),
    }
}

fn message(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn attention(
    item: &Decision,
    rule: &str,
    grant: bool,
) -> Result<phux_lua::attention::Attention, String> {
    let kind = serde_json::to_value(&item.payload).map_err(message)?;
    let metadata = json!({
        "kind":kind["kind"], "state":item.state, "urgency":item.urgency,
        "harness":item.provenance.harness, "source":item.source
    });
    phux_lua::attention::evaluate(rule, &metadata, grant).map_err(message)
}

fn rank(items: &mut Vec<Decision>, rule: Option<&str>) -> Result<(), String> {
    if let Some(rule) = rule {
        let views = items
            .iter()
            .map(|item| attention(item, rule, false))
            .collect::<Result<Vec<_>, _>>()?;
        let mut rows = views.into_iter();
        items.retain_mut(|item| {
            let Some(view) = rows.next() else { return true };
            item.urgency = view.urgency.unwrap_or(item.urgency);
            !view.hide
        });
    }
    phux_work::decision::rank(items);
    Ok(())
}

fn take_rule(params: &mut Value) -> Result<Option<String>, String> {
    params
        .as_object_mut()
        .and_then(|map| map.remove("rule"))
        .map(|value| serde_json::from_value(value).map_err(message))
        .transpose()
}

/// Who a decision call acts as. One that changes a decision is not made
/// while that could not be checked.
pub(super) fn actor(method: &str) -> Result<String, String> {
    let caller = crate::environment::caller(None);
    let caller = match method {
        "decision.list" | "decision.get" | "decision.events" => Ok(caller),
        _ => caller.checked(),
    };
    crate::environment::caller_address(caller).map_err(|refusal| refusal.err.message)
}

pub(super) fn call(
    socket: Option<&Path>,
    client: &phux_work::Client,
    method: &str,
    params: Value,
) -> Result<Value, String> {
    if client.is_remote() {
        return client
            .decision(&actor(method)?, method, params)
            .map_err(message);
    }
    let live = params["id"]
        .as_str()
        .is_some_and(|id| id.starts_with("live:"));
    let path = socket.map_or_else(phux_config::socket::default_socket_path, Path::to_owned);
    match method {
        "decision.list" => list(&path, client, params),
        "decision.get" | "decision.act" if live => super::build_cli_runtime()
            .map_err(message)?
            .block_on(dispatch(&path, method, params)),
        _ => client
            .decision(&actor(method)?, method, params)
            .map_err(message),
    }
}

fn take_continuation(params: &mut Value) -> Option<String> {
    let continuation = params["cursor"]
        .as_str()
        .and_then(|s| s.strip_prefix("live:"))
        .map(str::to_owned);
    if continuation.is_some() || params["cursor"].is_null() {
        params.as_object_mut()?.remove("cursor");
    }
    continuation
}

fn list(path: &Path, client: &phux_work::Client, mut params: Value) -> Result<Value, String> {
    let rule = take_rule(&mut params);
    let continuation = take_continuation(&mut params);
    let mut document = client
        .decision(&actor("decision.list")?, "decision.list", params.clone())
        .map_err(message)?;
    let mut items: Vec<Decision> =
        serde_json::from_value(document["items"].take()).map_err(message)?;
    if params["cursor"].is_null() && (params["state"].is_null() || params["state"] == "needs_you") {
        merge(path, &mut document, &mut items, params["source"].as_str());
    }
    if let Err(error) = rule.and_then(|rule| rank(&mut items, rule.as_deref())) {
        // An earlier page may have hidden a row. Restart at the beginning
        // without the failed rule, even if the error was on a later page.
        params["cursor"] = Value::Null;
        let mut fallback = list(path, client, params)?;
        fallback["rule_error"] = Value::String(error);
        return Ok(fallback);
    }
    page(&params, &mut document, &items, continuation.as_deref())?;
    Ok(document)
}

// Live rows can overflow the first keeper page. Drain that merged page
// before passing back the keeper's untouched continuation. A changing
// owner invalidates a partial read instead of skipping a different row.
fn page(
    params: &Value,
    document: &mut Value,
    items: &[Decision],
    cursor: Option<&str>,
) -> Result<(), String> {
    use sha2::{Digest as _, Sha256};
    let limit =
        usize::try_from(params["limit"].as_u64().unwrap_or(100).clamp(1, 500)).map_err(message)?;
    if items.len() <= limit && cursor.is_none() {
        document["items"] = serde_json::to_value(items).map_err(message)?;
        return Ok(());
    }
    let bytes = serde_json::to_vec(&(params, &*document, items)).map_err(message)?;
    let key = hex::encode(Sha256::digest(bytes));
    let offset = match cursor {
        None => 0,
        Some(value) => value
            .strip_prefix(&key)
            .and_then(|s| s.strip_prefix(':'))
            .and_then(|n| n.parse::<usize>().ok())
            .filter(|n| *n < items.len())
            .ok_or("stale live cursor; restart list")?,
    };
    let end = (offset + limit).min(items.len());
    document["items"] = serde_json::to_value(&items[offset..end]).map_err(message)?;
    if end < items.len() {
        document["next_cursor"] = json!(format!("live:{key}:{end}"));
    }
    Ok(())
}

fn merge(path: &Path, document: &mut Value, items: &mut Vec<Decision>, source: Option<&str>) {
    let rows = super::build_cli_runtime()
        .map_err(message)
        .and_then(|rt| rt.block_on(snapshot(path)));
    match rows {
        Ok((rows, warning)) => {
            items.extend(
                rows.into_iter()
                    .map(|live| live.item)
                    .filter(|item| source.is_none_or(|filter| item.source == filter)),
            );
            if let Some(warning) = warning {
                document["live_error"] = Value::String(warning);
            }
        }
        Err(error) => document["live_error"] = Value::String(error),
    }
}

async fn snapshot(path: &Path) -> Result<(Vec<Live>, Option<String>), String> {
    let mut conn = approvals::connect(&Dial::uds(path), "phux decision".into(), false)
        .await
        .map_err(message)?;
    let mut rows = Vec::new();
    let mut warnings = Vec::new();
    match approvals::list(&mut conn).await {
        Ok(records) => rows.extend(records.into_iter().map(hold)),
        Err(error) => warnings.push(message(error)),
    }
    if let Err(error) = questions::collect(&mut conn, &mut rows).await {
        warnings.push(error);
    }
    Ok((rows, (!warnings.is_empty()).then(|| warnings.join("; "))))
}

async fn dispatch(path: &Path, method: &str, mut params: Value) -> Result<Value, String> {
    let (rows, warning) = snapshot(path).await?;
    let mut live = rows
        .into_iter()
        .find(|row| params["id"] == row.item.id)
        .ok_or_else(|| warning.unwrap_or_else(|| "decision is no longer pending".into()))?;
    if method == "decision.act" {
        let rule = take_rule(&mut params)?;
        let act: Act = serde_json::from_value(params).map_err(message)?;
        live.validate(&act, rule.as_deref())?;
        live.item.state = live.route.submit(path, &live.item, &act).await?;
        live.item.actions.clear();
        live.item.revision += 1;
        live.item.updated_at_ms = phux_resource::now_unix_ms();
        live.item.value = act.value;
    }
    Ok(json!({"schema_version":1,"item":live.item}))
}

impl Route {
    async fn submit(self, path: &Path, item: &Decision, act: &Act) -> Result<State, String> {
        match self {
            Self::Observe => Err("observation only".into()),
            Self::Hold(record) => decide(path, &record, act).await,
            Self::Provider(reference, options) => {
                questions::answer(path, reference, &options, item, act).await
            }
        }
    }
}

impl Live {
    fn validate(&self, act: &Act, rule: Option<&str>) -> Result<(), String> {
        if act.expected_revision != self.item.revision || act.request_id.trim().is_empty() {
            return Err("stale revision or missing request id".into());
        }
        if !self.item.actions.iter().any(|cap| cap.action == act.action) {
            return Err("action not available".into());
        }
        if let Some(rule) = rule {
            let grant = matches!(&self.route, Route::Hold(record)
                if record.credential.is_none() && record.requester.credential_id.is_some())
                && act.action == Action::Approve;
            if !attention(&self.item, rule, grant)?.approve {
                return Err("rule did not approve this hold".into());
            }
        }
        Ok(())
    }
}

async fn decide(path: &Path, record: &Approval, act: &Act) -> Result<State, String> {
    let id = ApprovalId::parse(&record.id).ok_or("invalid approval id")?;
    let decision = match (act.action, &act.value) {
        (Action::Approve, None) => approvals::Decision::Approve,
        (Action::Deny, None) => approvals::Decision::Deny,
        _ => return Err("expected approve or deny without a value".into()),
    };
    let mut conn = approvals::connect(&Dial::uds(path), "phux decision".into(), false)
        .await
        .map_err(message)?;
    approvals::decide(&mut conn, id, decision)
        .await
        .map_err(message)?;
    Ok(State::Resolved)
}
