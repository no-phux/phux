/// A tool-level failure: surfaced to the caller as a `tools/call` result
/// with `isError: true`, never as a process crash.
#[derive(Clone, Debug)]
pub(crate) struct ToolError(pub(crate) String, Value);

impl ToolError {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        let message = message.into();
        let document = serde_json::from_str::<Value>(&message)
            .ok()
            .filter(Value::is_object)
            .unwrap_or_else(|| json!({ "schema_version": 1, "error": { "code": "tool_error", "message": message } }));
        Self(message, document)
    }

    pub(crate) const fn with_document(message: String, document: Value) -> Self {
        Self(message, document)
    }

    pub(crate) fn document(&self) -> Value {
        self.1.clone()
    }
}

impl std::error::Error for ToolError {}

impl std::fmt::Display for ToolError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// A refusal on the CLI's one-line `--json` error contract, so the tool
/// error carries the stable `code` a caller branches on.
pub(crate) fn contract_error(
    code: &'static str,
    message: impl Into<String>,
    remedy: &str,
    exit_code: u8,
) -> ToolError {
    refusal_error(&Refusal::new(code, message, remedy), exit_code)
}

/// `refusal` rendered as the shared [`error_document`], the tool error's
/// text and its structured document alike.
pub(crate) fn refusal_error(refusal: &Refusal, exit_code: u8) -> ToolError {
    let document = error_document(refusal, exit_code);
    ToolError::with_document(document.to_string(), document)
}
