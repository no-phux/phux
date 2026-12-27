// -----------------------------------------------------------------------------
// Shared helpers.
// -----------------------------------------------------------------------------

/// Enforce a strict object schema at runtime (JSON Schema is advisory at
/// the MCP boundary): an object, no unknown keys, every required key.
pub(crate) fn strict_object(
    args: &Value,
    allowed: &[&str],
    required: &[&str],
) -> Result<(), ToolError> {
    let object = args
        .as_object()
        .ok_or_else(|| ToolError::new("tool arguments must be an object"))?;
    if let Some(key) = object.keys().find(|key| !allowed.contains(&key.as_str())) {
        return Err(ToolError::new(format!("unknown argument `{key}`")));
    }
    if let Some(key) = required.iter().find(|key| !object.contains_key(**key)) {
        return Err(ToolError::new(format!("missing required argument `{key}`")));
    }
    Ok(())
}

/// Parse a selector, naming the bad input in the error.
pub(crate) fn parse_selector(raw: &str) -> Result<Selector, ToolError> {
    selector::parse(raw).map_err(|err| ToolError::new(format!("invalid target '{raw}': {err}")))
}

/// The explicit socket path, else `$PHUX_SOCKET`, else the daemon default.
fn socket_path(explicit: Option<&str>) -> PathBuf {
    explicit.map_or_else(phux_config::socket::default_socket_path, PathBuf::from)
}

/// The `socket` argument if it is a string, else the default.
pub(crate) fn socket_or_default(args: &Value) -> PathBuf {
    socket_path(str_arg(args, "socket"))
}

/// The `socket` argument, which must be a string when present.
///
/// # Errors
///
/// A present `socket` that is not a string.
pub(crate) fn socket_arg(args: &Value) -> Result<PathBuf, ToolError> {
    match args.get("socket") {
        None => socket_field(None),
        Some(Value::String(path)) => socket_field(Some(path)),
        Some(_) => Err(ToolError::new("`socket` must be a string")),
    }
}

/// A parsed request's `socket`, else the default. A share key may not set it.
///
/// # Errors
///
/// A `socket` under `PHUX_SHARE_KEY`.
pub(crate) fn socket_field(socket: Option<&str>) -> Result<PathBuf, ToolError> {
    if crate::share_tools::share_key_set() && socket.is_some() {
        return Err(ToolError::new(
            "a share key cannot set `socket`; share calls use this process's owner socket",
        ));
    }
    Ok(socket_path(socket))
}

/// Read an optional string argument from a tool's params object.
pub(crate) fn str_arg<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str)
}

/// Read a required string argument.
pub(crate) fn required_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, ToolError> {
    str_arg(args, key).ok_or_else(|| ToolError::new(format!("missing required string `{key}`")))
}
