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
    

}
