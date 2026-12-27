use crate::commands::json_err::{Refusal, codes};
use crate::exit_codes::EXIT_USAGE;

impl crate::commands::AskArgs {
    /// The question, or `None` for the answer to an earlier one.
    pub(crate) fn asks(&self) -> Result<Option<&str>, Refusal> {
        let why = match (&self.question, &self.result) {
            (Some(question), None) => return Ok(Some(question)),
            (None, Some(_)) => return Ok(None),
            (None, None) => "ask needs a question",
            (Some(_), Some(_)) => "--result asks nothing, so it takes no question",
        };
        Err(Refusal::new(codes::USAGE_ERROR, why, "", EXIT_USAGE))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn satellite_success_outputs_canonical_selector() {
        let pane = ResourceId::satellite("region/@build", 7);
        let payload = AskedPayload {
            id: "q1".to_owned(),
            question: "Continue?".to_owned(),
            suggestions: vec!["yes".to_owned()],
            elapsed_seconds: Some(5),
            resource: None,
        };
        let doc = serde_json::json!(payload.document(&pane));
        assert_eq!(doc["schema_version"], 1);
        assert_eq!(doc["terminal"], "region/@build/@7");
        assert_eq!(
            success_text(&pane, &payload),
            "reported ask q1 to region/@build/@7"
        );
    }
}
