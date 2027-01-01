use phux_client::native_agent::questions::QuestionsRequest;
use serde_json::Value;

use crate::cli_tools::typed_schema;

pub(super) fn schema() -> Value {
    typed_schema::<QuestionsRequest>(
        "phux_agent_questions",
        "Read the server's current questions for one exact resource. Structured callbacks and \
         advisory PTY evidence are distinct. This tool cannot answer questions or grant approval.",
    )
}
