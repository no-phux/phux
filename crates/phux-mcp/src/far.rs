//! A tool call whose target is on a computer you added: `box/@2`, `box/work`.
//!
//! `phux target-pipe` opens the way there, as it does for the command line.
//! The tool runs with that socket and the plain target. Its answer names the
//! `computer`, and `resource_id` keeps it, because `@2` here is another pane.

use std::process::Stdio;

use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, BufReader};
use tokio::process::{ChildStdin, Command};

use crate::tools::{self, ToolError, contract_error};

#[derive(Deserialize)]
struct Way {
    computer: String,
    socket: String,
    targets: Vec<String>,
}

/// Run the tool `name`, on the computer that its targets name.
pub(crate) async fn dispatch(name: &str, mut args: Value) -> Result<Value, ToolError> {
    let named = targets(name, &args);
    let far = if named.is_empty() || args.get("socket").is_some() {
        None
    } else {
        open(name, named.iter().map(|(_, target)| target.as_str())).await?
    };
    let Some((way, _open)) = far else {
        return tools::dispatch(name, &args)
            .await
            .map(crate::contracts::result_document)
            .map_err(|why| {
                if named.is_empty() {
                    why
                } else {
                    by_number(name, &why)
                }
            });
    };
    if let Some(why) = only_here(name, &args) {
        return Err(contract_error(
            "usage_error",
            format!("{name} does not reach '{}': {why}", way.computer),
            "name a pane of this computer, or run it with phux_run in a pane there",
            2,
        ));
    }
    for ((key, _), target) in named.iter().zip(way.targets) {
        args[*key] = json!(target);
    }
    args["socket"] = json!(way.socket);
    match tools::dispatch(name, &args).await {
        Ok(answer) => Ok(there(
            crate::contracts::result_document(answer),
            &way.computer,
        )),
        Err(why) => Err(ToolError::with_document(
            why.to_string(),
            there(why.document(), &way.computer),
        )),
    }
}

fn reads(name: &str) -> bool {
    crate::tool_table::hints_for(name).is_some_and(|hints| hints.read_only)
}

/// The error of a tool that looked only here for a name on another computer.
fn by_number(name: &str, why: &ToolError) -> ToolError {
    let mut document = why.document();
    if !reads(name) {
        document["remedy"] =
            json!("to change something on a computer you added, name the pane as HOST/@N");
    }
    ToolError::with_document(document.to_string(), document)
}

/// The arguments of `name` that are targets on a computer you added.
fn targets(name: &str, args: &Value) -> Vec<(&'static str, String)> {
    let keys: &[&str] = match name {
        "phux_rename" | "phux_detach" | "phux_organize" => &["session"],
        "phux_swap_pane" => &["first", "second"],
        "phux_move_pane" => &["source", "target"],
        "phux_insert_pane" => &["target", "new_pane"],
        "phux_app_close" => &["pane"],
        "phux_ask" => &["target", "surface"],
        _ => &["target"],
    };
    let named: Vec<_> = keys
        .iter()
        .filter_map(|key| Some((*key, args.get(*key)?.as_str()?.to_owned())))
        .collect();
    let added = |target: &str| {
        let plain = phux_client::selector::parse(target)
            .map_or_else(|_| target.to_owned(), |t| t.to_string());
        plain.split_once('/').is_some_and(|(computer, _)| {
            phux_config::loader::load()
                .is_ok_and(|config| config.remote.iter().any(|remote| remote.name == computer))
        })
    };
    if named
        .iter()
        .any(|(_, target)| target.contains('/') && added(target))
    {
        named
    } else {
        Vec::new()
    }
}

/// Why a tool works on this computer and its linked ones alone.
fn only_here(name: &str, args: &Value) -> Option<&'static str> {
    match name {
        "phux_launch" | "phux_agent_start" => {
            Some("it starts an agent with the programs and settings of this computer")
        }
        "phux_app_open" => Some("it starts an app of this computer"),
        "phux_spawn" if args["display"] == json!(true) => {
            Some("it starts a display of this computer")
        }
        _ => None,
    }
}

/// The way to the computer of `named`, open until its second half is dropped.
/// `None` when a linked computer or a session here has that name.
///
/// A tool that changes something reaches it only by `box/@2`.
async fn open(
    name: &str,
    named: impl Iterator<Item = &str>,
) -> Result<Option<(Way, ChildStdin)>, ToolError> {
    let lost = |why: std::io::Error| ToolError::new(format!("phux target-pipe: {why}"));
    let mut child = Command::new(crate::cli_adapter::phux_program())
        .arg("target-pipe")
        .args(reads(name).then_some("--reads"))
        .arg("--")
        .args(named)
        .env_remove(crate::successor::SUCCESSOR_ENV)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(lost)?;
    let (Some(open), Some(said), Some(mut why)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        return Err(ToolError::new("phux target-pipe has no pipes"));
    };
    let mut line = String::new();
    BufReader::new(said)
        .read_line(&mut line)
        .await
        .map_err(lost)?;
    if line.is_empty() {
        let mut refusal = String::new();
        why.read_to_string(&mut refusal).await.map_err(lost)?;
        return Err(ToolError::new(refusal.trim()));
    }
    let way: Option<Way> = serde_json::from_str(&line)
        .map_err(|err| ToolError::new(format!("phux target-pipe: {err}")))?;
    Ok(way.map(|way| (way, open)))
}

/// `document` as it is from here: it says whose pane numbers it has.
fn there(mut document: Value, computer: &str) -> Value {
    document["computer"] = json!(computer);
    if let Some(id) = document.get_mut("resource_id") {
        *id = json!(format!("{computer}/{}", id.as_str().unwrap_or_default()));
    }
    document
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_from_another_computer_carries_its_name() {
        assert_eq!(
            there(json!({ "terminal_id": 9, "resource_id": "@9" }), "box"),
            json!({ "terminal_id": 9, "resource_id": "box/@9", "computer": "box" })
        );
        assert_eq!(there(json!({}), "box"), json!({ "computer": "box" }));
    }

    #[test]
    fn a_target_without_an_added_computer_opens_no_way() {
        let args = json!({ "target": "@2", "session": "box/work" });
        assert!(targets("phux_snapshot", &args).is_empty());
    }
}
