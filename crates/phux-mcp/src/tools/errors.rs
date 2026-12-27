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

/// A transport failure on the `--json` error contract, classified by the
/// same [`transport_refusal`] as the CLI: `no_server`,
/// `server_disconnected`, or `transport`.
pub(crate) fn transport_error(err: &AttachError, socket: &Path, verb: &str) -> ToolError {
    render_transport_error(err, socket, verb, recovery_pid(err, socket))
}

/// The socket owner's pid, looked up only for the old-protocol recovery.
fn recovery_pid(err: &AttachError, socket: &Path) -> Option<i32> {
    phux_client::attach::is_incompatible_protocol(err)
        .then(|| phux_client::explain::server_pid(socket))
        .flatten()
}

/// [`transport_error`] with the server pid already resolved, so tests can pin
/// both the known-pid and unknown-pid recoveries.
pub(crate) fn render_transport_error(
    err: &AttachError,
    socket: &Path,
    verb: &str,
    pid: Option<i32>,
) -> ToolError {
    refusal_error(&transport_refusal(err, socket, verb, pid), 1)
}
