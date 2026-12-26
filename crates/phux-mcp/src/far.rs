//! A tool call whose target is on a computer you added: `box/@2`, `box/work`.
//!
//! `phux target-pipe` opens the way there, as it does for the command line.
//! The tool runs with that socket and the plain target. Its answer names the
//! `computer`, and `resource_id` keeps it, because `@2` here is another pane.

use std::process::Stdio;

use phux_client::contract::codes;
use phux_client::selector::{self, Selector};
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
    if crate::line_two::serves(&args) {
        return by_verb(name, &args).await;
    }
    let named = targets(name, &args);
    let far = if named.is_empty() || args.get("socket").is_some() {
        None
    } else {
        open(
            reads(name, &args),
            named.iter().map(|(_, target)| target.as_str()),
        )
        .await?
    };
    let Some((way, _open)) = far else {
        return tools::dispatch(name, &args)
            .await
            .map(crate::contracts::result_document)
            .map_err(|why| {
                if named.is_empty() || reads(name, &args) {
                    why
                } else {
                    by_number(&named, why)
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
        Err(why) => Err(failed(&why, &way.computer)),
    }
}

/// Run `name` on a 2.0 server: the verb goes to the other computer itself.
///
/// Of `box/@2` it is certain where it is. `box/work` may also be a session
/// here, so no `resource_id` is made of the number in the answer: `@2` there
/// is another pane than `@2` here.
async fn by_verb(name: &str, args: &Value) -> Result<Value, ToolError> {
    let answer = tools::dispatch(name, args).await?;
    let Some(far) = answers_for(name, args) else {
        return Ok(crate::contracts::result_document(answer));
    };
    match selector::parse(far) {
        Ok(Selector::SatelliteResourceId { host, .. }) => {
            Ok(there(crate::contracts::result_document(answer), &host))
        }
        _ => Ok(answer),
    }
}

/// The target that says which computer the answer is from. Of a pane put in
/// from there, both numbers in the answer are of here.
fn answers_for<'a>(name: &str, args: &'a Value) -> Option<&'a str> {
    let keys = match name {
        "phux_insert_pane" => &["target"],
        _ => target_keys(name),
    };
    let mut targets = keys.iter().filter_map(|key| args[*key].as_str());
    targets.find(|target| target.contains('/'))
}

/// Whether `name` only shows what is there. Those named here attach to do it,
/// and so carry no read-only hint.
fn reads(name: &str, args: &Value) -> bool {
    let lists_tags = name == "phux_tag" && args["action"] == "ls";
    lists_tags
        || matches!(
            name,
            "phux_git"
                | "phux_agent_log"
                | "phux_tree_snapshot"
                | "phux_tree_wait"
                | "phux_surface_snapshot"
        )
        || crate::tool_table::hints_for(name).is_some_and(|hints| hints.read_only)
}

/// The error of a tool that ran on `computer`. It knows only the socket of the
/// way there, so a lost connection is said anew.
fn failed(why: &ToolError, computer: &str) -> ToolError {
    let document = there(why.document(), computer);
    let code = document["error"]["code"].as_str().unwrap_or_default();
    if ![
        codes::NO_SERVER,
        codes::SERVER_DISCONNECTED,
        codes::TRANSPORT,
    ]
    .contains(&code)
    {
        return ToolError::with_document(why.to_string(), document);
    }
    let mut lost = contract_error(
        codes::TRANSPORT,
        format!("the computer '{computer}' is not reached, or the way there was lost"),
        "`phux host ls` shows whether it is there; look at the result before you repeat a change",
        1,
    )
    .document();
    lost["computer"] = json!(computer);
    ToolError::with_document(lost.to_string(), lost)
}

/// The error of a tool that looked only here for a name on another computer.
fn by_number(named: &[(&str, String)], why: ToolError) -> ToolError {
    let is_name = |target: &str| {
        !matches!(
            selector::parse(target),
            Ok(Selector::ResourceId(_) | Selector::SatelliteResourceId { .. })
        )
    };
    let missed = why.document()["error"]["code"] == codes::NO_SUCH_TARGET;
    if !missed || !named.iter().any(|(_, target)| is_name(target)) {
        return why;
    }
    let mut document = why.document();
    document["remedy"] =
        json!("to change something on a computer you added, name the pane as HOST/@N");
    ToolError::with_document(document.to_string(), document)
}

/// The arguments of `name` that are targets.
fn target_keys(name: &str) -> &'static [&'static str] {
    match name {
        "phux_rename" => &["session"],
        "phux_swap_pane" => &["first", "second"],
        "phux_move_pane" => &["source", "target"],
        "phux_insert_pane" => &["target", "new_pane"],
        "phux_app_close" => &["pane"],
        "phux_ask" => &["target", "surface"],
        _ => &["target"],
    }
}

/// The arguments of `name` that are targets on a computer you added.
fn targets(name: &str, args: &Value) -> Vec<(&'static str, String)> {
    let named: Vec<_> = target_keys(name)
        .iter()
        .filter_map(|key| Some((*key, args.get(*key)?.as_str()?.to_owned())))
        .collect();
    let added = |target: &str| {
        let plain = selector::parse(target).map_or_else(|_| target.to_owned(), |t| t.to_string());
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
    reads: bool,
    named: impl Iterator<Item = &str>,
) -> Result<Option<(Way, ChildStdin)>, ToolError> {
    let lost = |why: std::io::Error| ToolError::new(format!("phux target-pipe: {why}"));
    let mut child = Command::new(crate::cli_adapter::phux_program())
        .arg("target-pipe")
        .args(reads.then_some("--reads"))
        .arg("--")
        .args(named)
        .env_remove("PHUX_MCP_PID")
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
    fn a_pane_put_in_from_there_is_answered_from_here() {
        let from = |name, args| answers_for(name, &args).map(str::to_owned);
        let put = json!({ "target": "@1", "new_pane": "box/@3" });
        assert_eq!(from("phux_insert_pane", put), None);
        let there = Some("box/@3".to_owned());
        assert_eq!(from("phux_kill", json!({ "target": "box/@3" })), there);
    }

    #[test]
    fn a_lost_way_is_told_of_the_computer_and_not_of_its_socket() {
        let lost = contract_error(codes::NO_SERVER, "no server at /tmp/x/s", "start one", 1);
        let said = failed(&lost, "box").document();
        assert_eq!(said["error"]["code"], codes::TRANSPORT);
        assert_eq!(said["computer"], "box");
        let text = said.to_string();
        assert!(
            text.contains("'box' is not reached") && !text.contains("/tmp/x/s"),
            "{text}"
        );
        let miss = contract_error(codes::NO_SUCH_TARGET, "no such target: @9", "look", 1);
        assert_eq!(
            failed(&miss, "box").document()["error"]["code"],
            codes::NO_SUCH_TARGET
        );
    }

    #[test]
    fn only_a_name_that_was_missed_is_told_to_be_a_number() {
        let remedy = |target: &str, why: ToolError| {
            by_number(&[("target", target.to_owned())], why).document()["remedy"].clone()
        };
        let miss = || contract_error(codes::NO_SUCH_TARGET, "no such target: x", "look", 1);
        assert!(remedy("box/work", miss()).to_string().contains("HOST/@N"));
        assert_eq!(remedy("box/@2", miss()), "look");
        let unsure = contract_error("usage_error", "confirm must be true", "confirm it", 2);
        assert_eq!(remedy("box/work", unsure), "confirm it");
    }

    #[test]
    fn a_look_at_tags_follows_a_name_and_a_change_of_them_does_not() {
        assert!(reads("phux_tag", &json!({ "action": "ls" })));
        assert!(!reads("phux_tag", &json!({ "action": "add" })));
        assert!(!reads("phux_tag", &json!({})));
    }

    #[test]
    fn a_target_without_an_added_computer_opens_no_way() {
        let args = json!({ "target": "@2", "session": "box/work" });
        assert!(targets("phux_snapshot", &args).is_empty());
    }
}
