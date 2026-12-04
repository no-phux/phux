//! `target.resolve`: sessions, windows, and blocks by id, label, or a
//! window's position.

use phux_protocol::wire::info::{SessionInfo, SessionSnapshot};
use serde_json::{Map, Value, json};

use crate::host::{ApiError, Args};

use super::conn::{Ctx, find_session};
use super::view::{self, Arranged};
use super::{ids, server};

/// One thing a query can match.
#[derive(Debug, Clone)]
struct Target {
    kind: &'static str,
    /// Every string the target answers to.
    names: Vec<String>,
    /// A window's 1-based position.
    ordinal: Option<usize>,
    /// The resolved target's document.
    doc: Value,
}

/// `target.resolve`.
pub(super) async fn resolve(ctx: &mut Ctx, args: &Args) -> Result<Value, ApiError> {
    let kinds = strings(args.get("kinds"))?;
    let queries = strings(args.get("queries"))?;
    let snapshot = ctx.snapshot().await?;
    let scoped = scope_session(&snapshot, args)?;
    let mut targets = Vec::new();
    for session in &snapshot.sessions {
        let in_scope = scoped.as_ref().is_none_or(|scoped| scoped.id == session.id);
        targets.push(session_target(session));
        if in_scope {
            let arranged = ctx.arranged(session.id).await?;
            targets.extend(session_children(&snapshot, session, &arranged));
        }
    }
    targets.push(client_target());
    let wanted =
        |target: &&Target| kinds.is_empty() || kinds.iter().any(|kind| kind == target.kind);
    let results: Vec<Value> = queries
        .iter()
        .map(|query| answer(query, targets.iter().filter(wanted)))
        .collect();
    Ok(json!({ "results": results }))
}

fn strings(value: Option<&Value>) -> Result<Vec<String>, ApiError> {
    match value {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| item.as_str().map(str::to_owned))
            .collect::<Option<_>>()
            .ok_or_else(|| ApiError::bad_request("kinds and queries must be lists of strings")),
        Some(_) => Err(ApiError::bad_request(
            "kinds and queries must be lists of strings",
        )),
    }
}

/// The session `scope.session` or `context.session_id` names, if either.
fn scope_session(snapshot: &SessionSnapshot, args: &Args) -> Result<Option<SessionInfo>, ApiError> {
    let field = |table: &str, name: &str| {
        args.get(table)
            .and_then(|table| table.get(name))
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    let Some(query) = field("scope", "session").or_else(|| field("context", "session_id")) else {
        return Ok(None);
    };
    find_session(snapshot, &query).cloned().map(Some)
}

fn session_target(session: &SessionInfo) -> Target {
    Target {
        kind: "session",
        names: vec![
            ids::session_id(session),
            ids::session_token(session),
            session.name.clone(),
        ],
        ordinal: None,
        doc: json!({
            "kind": "session",
            "session_id": ids::session_id(session),
            "label": session.name,
        }),
    }
}

fn session_children(
    snapshot: &SessionSnapshot,
    session: &SessionInfo,
    arranged: &Arranged,
) -> Vec<Target> {
    let token = ids::session_token(session);
    let session_id = ids::session_id(session);
    let mut out = Vec::new();
    for (index, group) in arranged.doc.groups.iter().enumerate() {
        let window_id = ids::window_id(&token, &group.id);
        let label = view::window_label(group);
        out.push(Target {
            kind: "window",
            names: vec![window_id.clone(), label.clone()],
            ordinal: Some(index + 1),
            doc: json!({
                "kind": "window",
                "session_id": session_id,
                "window_id": window_id,
                "label": label,
                "ordinal": index + 1,
                "where": format!("window {}", index + 1),
            }),
        });
    }
    for info in view::session_blocks(snapshot, session) {
        let block_id = ids::block_id(&info.id);
        let mut doc = Map::new();
        doc.insert("kind".into(), "block".into());
        doc.insert("session_id".into(), session_id.clone().into());
        doc.insert("block_id".into(), block_id.clone().into());
        doc.insert("label".into(), view::block_label(info).into());
        match view::group_of(&arranged.doc, &info.id) {
            Some(group) => {
                doc.insert("window_id".into(), ids::window_id(&token, &group.id).into());
            }
            None => {
                doc.insert("where".into(), "detached".into());
            }
        }
        out.push(Target {
            kind: "block",
            names: vec![block_id, view::block_label(info).to_owned()],
            ordinal: None,
            doc: Value::Object(doc),
        });
    }
    out
}

fn client_target() -> Target {
    Target {
        kind: "client",
        names: vec![server::client_id()],
        ordinal: None,
        doc: json!({ "kind": "client", "client_id": server::client_id(), "label": "phux-lua" }),
    }
}

/// Whether `target` answers to `query`.
fn matches(target: &Target, query: &str) -> bool {
    let block = target.kind == "block"
        && super::ids::parse_block(query)
            .ok()
            .map(|id| ids::block_id(&id))
            .as_ref()
            == target.names.first();
    block
        || target.names.iter().any(|name| name == query)
        || target.ordinal.is_some_and(|n| query.parse() == Ok(n))
}

fn answer<'a>(query: &str, targets: impl Iterator<Item = &'a Target>) -> Value {
    let found: Vec<&Target> = targets.filter(|target| matches(target, query)).collect();
    match found.as_slice() {
        [] => {
            json!({ "query": query, "status": "not_found", "reason": format!("nothing matches {query:?}") })
        }
        [one] => json!({ "query": query, "status": "resolved", "target": one.doc }),
        many => json!({
            "query": query,
            "status": "ambiguous",
            "reason": format!("{} things match {query:?}", many.len()),
            "candidates": many.iter().map(|target| target.doc.clone()).collect::<Vec<_>>(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(ordinal: usize, label: &str) -> Target {
        Target {
            kind: "window",
            names: vec![format!("window:s/{ordinal}"), label.to_owned()],
            ordinal: Some(ordinal),
            doc: json!({ "label": label }),
        }
    }

    #[test]
    fn queries_resolve_by_id_label_or_ordinal() {
        let targets = [window(1, "code"), window(2, "logs"), window(3, "logs")];
        assert_eq!(answer("2", targets.iter())["target"]["label"], "logs");
        assert_eq!(answer("code", targets.iter())["status"], "resolved");
        let ambiguous = answer("logs", targets.iter());
        assert_eq!(ambiguous["status"], "ambiguous");
        assert_eq!(ambiguous["candidates"].as_array().unwrap().len(), 2);
        assert_eq!(answer("nope", targets.iter())["status"], "not_found");
    }

    #[test]
    fn blocks_match_any_spelling_of_their_id() {
        let block = Target {
            kind: "block",
            names: vec!["block:7".into(), "shell".into()],
            ordinal: None,
            doc: Value::Null,
        };
        for query in ["block:7", "@7", "7", "shell"] {
            assert!(matches(&block, query), "{query}");
        }
        assert!(!matches(&block, "8"));
    }
}
