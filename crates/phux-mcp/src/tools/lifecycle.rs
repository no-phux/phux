/// `phux_new` — `phux new --json` for a named session, without attaching.
async fn phux_new(args: &Value, phux: &CliAdapter) -> Result<Value, ToolError> {
    crate::cli_inputs::strict(args, &new_schema())?;
    let mut args = args.clone();
    args["lifetime"] = json!(args["lifetime"] == "ephemeral");
    phux
        .run_json(
            crate::cli_inputs::argv("phux_new", &args),
            crate::cli_adapter::DEFAULT_CALL_TIMEOUT,
        )
        .await
}
