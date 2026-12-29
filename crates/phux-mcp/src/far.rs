//! A tool call whose target is on a computer you added: `box/@2`, `box/work`.
//!
//! The verb goes there itself. Its answer names the `computer`, and
//! `resource_id` keeps it, because `@2` here is another pane.

use phux_client::selector::{self, Selector};
use serde_json::{Value, json};

use crate::contracts::result_document;
use crate::tools::{self, ToolError};

/// Run the tool `name`, wherever its targets are.
///
/// Of `box/@2` it is certain where it is. `box/work` may also be a session
/// here, so no `resource_id` is made of the number in the answer: `@2` there
/// is another pane than `@2` here.
pub(crate) async fn dispatch(name: &str, args: Value) -> Result<Value, ToolError> {
    let answer = tools::dispatch(name, &args).await?;
    let Some(far) = answers_for(name, &args) else {
        return Ok(result_document(answer));
    };
    match selector::parse(far) {
        Ok(Selector::SatelliteResourceId { host, .. }) => Ok(there(result_document(answer), &host)),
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

/// `document` as it is from here: it says whose pane numbers it has.
fn there(mut document: Value, computer: &str) -> Value {
    document["computer"] = json!(computer);
    // A spawn names its computer itself, so its id has it already.
    if let Some(id) = document.get_mut("resource_id")
        && let Some(bare) = id.as_str().filter(|id| !id.contains('/'))
    {
        *id = json!(format!("{computer}/{bare}"));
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
        let named = json!({ "resource_id": "box/@9" });
        assert_eq!(there(named, "box")["resource_id"], "box/@9");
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
}
