/// `phux_run` — run a command in the pane named by the selector.
async fn phux_run(args: &Value, phux: &CliAdapter) -> Result<Value, ToolError> {
    crate::cli_inputs::strict(args, &run_schema())?;
    let timeout_secs =
        crate::tools::bounded_timeout_secs(args, Some(RUN_DEFAULT_TIMEOUT_SECS))?;
    let mut args = args.clone();
    args["timeout_secs"] = json!(timeout_secs);
    // A failing command is a successful call reporting its `exit_code`.
    phux
        .run_json_mirrored_exit(
            crate::cli_inputs::argv("phux_run", &args),
            Duration::from_secs(timeout_secs.saturating_add(5)),
        )
        .await
}

/// Default `phux_run` timeout, matching `phux run`'s.
const RUN_DEFAULT_TIMEOUT_SECS: u64 = 600;
