use phux_client::native_agent::questions::{self, QuestionsRequest};
use serde_json::Value;

use crate::cli_tools::{typed_args, typed_schema};
use crate::tools::{ToolError, socket_arg};

pub(super) fn schema() -> Value {
    typed_schema::<QuestionsRequest>(
        "phux_agent_questions",
        "Read the server's current questions for one exact resource. Structured callbacks and \
         advisory PTY evidence are distinct. This tool cannot answer questions or grant approval.",
    )
}

pub(super) async fn current(args: &Value) -> Result<Value, ToolError> {
    let request = typed_args::<QuestionsRequest>(args)?;
    let target = questions::target(&request.target)
        .ok_or_else(|| ToolError::new("target must be an exact local @N or AUTHORITY/^RESOURCE"))?;
    let socket = socket_arg(args)?;
    let document = questions::current(&socket, target)
        .await
        .map_err(|error| ToolError::new(error.to_string()))?;
    serde_json::to_value(document).map_err(|error| ToolError::new(error.to_string()))
}
