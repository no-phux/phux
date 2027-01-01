//! `target.resolve`: sessions, windows and blocks by id, name, or a window's
//! position.

use serde_json::{Value, json};

use super::ids;
use super::line::{Line, core, find, sessions};
use super::server::client_id;
use super::view::{Whole, called, label};
use crate::host::{ApiError, Args};

/// One thing a query can match.
#[derive(Debug, Clone)]
struct Target {
    kind: &'static str,
    /// Every string it answers to.
    names: Vec<String>,
    /// A window's position, counted from 1.
    ordinal: Option<usize>,
    /// What is said of it.
    doc: Value,
}

pub(super) async fn resolve(line: &mut Line, args: &Args) -> Result<Value, ApiError> {
    let kinds = strings(args.get("kinds"))?;
    let queries = strings(args.get("queries"))?;
    let host = line.host().await?;
    let scope = scope(args).map(|query| find(&host, query)).transpose()?;
    let scope = scope.map(|session| session.key);
    let mut targets = Vec::new();
    for session in sessions(&host) {
        let key = core(&session.key)?;
        targets.push(session_target(ids::session(key), &session.name));
        if scope.is_none_or(|scope| scope == session.key) {
            line.watch_key(key).await?;
            targets.extend(inside(&line.whole()?));
        }
    }
    targets.push(client_target(line.link().await?.client()));
    targets.retain(|target| kinds.is_empty() || kinds.iter().any(|kind| kind == target.kind));
    let results: Vec<_> = queries
        .iter()
        .map(|query| answer(query, &targets))
        .collect();
    Ok(json!({ "results": results }))
}

fn strings(value: Option<&Value>) -> Result<Vec<String>, ApiError> {
    let wrong = || ApiError::bad_request("kinds and queries must be lists of strings");
    let items = match value {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(items) => items.as_array().ok_or_else(wrong)?,
    };
    let strings = items.iter().map(|item| item.as_str().map(str::to_owned));
    strings.collect::<Option<_>>().ok_or_else(wrong)
}

/// The session that `scope.session` or `context.session_id` names.
fn scope(args: &Args) -> Option<&str> {
    let field = |table: &str, name: &str| args.get(table)?.get(name)?.as_str();
    field("scope", "session").or_else(|| field("context", "session_id"))
}

fn session_target(id: String, name: &str) -> Target {
    let bare = id.trim_start_matches("session:").to_owned();
    Target {
        kind: "session",
        doc: json!({ "kind": "session", "session_id": id, "label": name }),
        names: vec![id, bare, name.to_owned()],
        ordinal: None,
    }
}

/// The windows and blocks of a session.
fn inside(whole: &Whole<'_>) -> Vec<Target> {
    let session = whole.view.session().key;
    let windows = whole.view.tabs().enumerate().map(|(index, tab)| {
        let (id, label) = (ids::window(session, tab.key), label(tab));
        let ordinal = index + 1;
        Target {
            kind: "window",
            names: vec![id.clone(), label.clone()],
            ordinal: Some(ordinal),
            doc: json!({
                "kind": "window",
                "session_id": ids::session(session),
                "window_id": id,
                "label": label,
                "ordinal": ordinal,
                "where": format!("window {ordinal}"),
            }),
        }
    });
    let blocks = whole.view.blocks().map(|block| {
        let mut doc = json!({
            "kind": "block",
            "session_id": ids::session(session),
            "block_id": ids::block(block.alias),
            "label": called(block),
        });
        match whole.view.tab_of(block.key) {
            Some(tab) => doc["window_id"] = ids::window(session, tab).into(),
            None => doc["where"] = "detached".into(),
        }
        Target {
            kind: "block",
            names: vec![ids::block(block.alias), called(block).to_owned()],
            ordinal: None,
            doc,
        }
    });
    windows.chain(blocks).collect()
}

fn client_target(client: u32) -> Target {
    let id = client_id(client);
    Target {
        kind: "client",
        doc: json!({ "kind": "client", "client_id": id, "label": "phux-lua" }),
        names: vec![id],
        ordinal: None,
    }
}

impl Target {
    fn answers_to(&self, query: &str) -> bool {
        let spelled = |query| ids::parse_block(query).map(ids::block).ok();
        let is_block = self.kind == "block" && spelled(query).as_ref() == self.names.first();
        is_block
            || self.names.iter().any(|name| name == query)
            || self
                .ordinal
                .is_some_and(|ordinal| query.parse() == Ok(ordinal))
    }
}

fn answer(query: &str, targets: &[Target]) -> Value {
    let found = targets.iter().filter(|target| target.answers_to(query));
    let found: Vec<_> = found.map(|target| &target.doc).collect();
    match found.as_slice() {
        [] => {
            let reason = format!("nothing matches {query:?}");
            json!({ "query": query, "status": "not_found", "reason": reason })
        }
        [one] => json!({ "query": query, "status": "resolved", "target": one }),
        many => json!({
            "query": query,
            "status": "ambiguous",
            "reason": format!("{} things match {query:?}", many.len()),
            "candidates": many,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(kind: &'static str, names: [&str; 2], ordinal: Option<usize>) -> Target {
        Target {
            kind,
            names: names.map(str::to_owned).to_vec(),
            ordinal,
            doc: json!({ "label": names[1] }),
        }
    }

    #[test]
    fn a_window_answers_to_its_id_its_name_and_its_position() {
        let targets = [
            target("window", ["window:s/1", "code"], Some(1)),
            target("window", ["window:s/2", "logs"], Some(2)),
            target("window", ["window:s/3", "logs"], Some(3)),
        ];
        assert_eq!(answer("2", &targets)["target"]["label"], "logs");
        assert_eq!(answer("code", &targets)["status"], "resolved");
        assert_eq!(answer("nope", &targets)["status"], "not_found");
        let several = answer("logs", &targets);
        assert_eq!(several["status"], "ambiguous");
        assert_eq!(several["candidates"].as_array().map(Vec::len), Some(2));
    }

    #[test]
    fn a_block_answers_to_each_spelling_of_its_id() {
        let block = target("block", ["block:7", "shell"], None);
        for query in ["block:7", "@7", "7", "shell"] {
            assert!(block.answers_to(query), "{query}");
        }
        assert!(!block.answers_to("8"));
    }
}
