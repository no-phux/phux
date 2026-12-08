/// `phux_send_keys` — send input to the pane named by the selector.
async fn phux_send_keys(args: &Value) -> Result<Value, ToolError> {
    let socket = socket_or_default(args);
    let selector = required_target(args)?;
    let keys = string_array(args, "keys")?;
    if keys.is_empty() {
        return Err(ToolError::new(
            "`keys` must be a non-empty array of strings",
        ));
    }
    if let Err(err) = phux_client::send_keys::check_keys(&keys) {
        return Err(ToolError::new(format!(
            "key {} ('{}') is not a key: {}; nothing was sent",
            err.index.saturating_add(1),
            err.spec,
            err.reason
        )));
    }
    let target = resolve_kinded(&socket, &selector, true).await?;
    target.require_terminal("phux_send_keys", Verb::SendKeys)?;
    if let Err(err) = phux_client::send_keys::send_to(&socket, target.id.clone(), &keys).await {
        let tool = "phux_send_keys";
        return Err(target.refused(tool, Verb::SendKeys, &socket, err).await);
    }
    let pane = target.id;
    Ok(json!({ "sent": true, "pane": pane_value(&pane) }))
}

/// `phux_paste` — one paste event into the pane named by the selector;
/// trusted by default, as `phux paste`.
async fn phux_paste(args: &Value) -> Result<Value, ToolError> {
    strict_object(
        args,
        &["target", "text", "untrusted", "socket"],
        &["target", "text"],
    )?;
    let socket = socket_or_default(args);
    let selector = required_target(args)?;
    let text = required_str(args, "text")?.to_owned();
    let untrusted = bool_arg(args, "untrusted").unwrap_or(false);
    let trust = if untrusted {
        PasteTrust::Untrusted
    } else {
        PasteTrust::Trusted
    };
    let target = resolve_kinded(&socket, &selector, true).await?;
    target.require_terminal("phux_paste", Verb::Paste)?;
    let pasted =
        phux_client::send_keys::paste_to(&socket, target.id.clone(), text.into_bytes(), trust);
    if let Err(err) = pasted.await {
        return Err(target.refused("phux_paste", Verb::Paste, &socket, err).await);
    }
    let pane = target.id;
    Ok(json!({ "sent": true, "pane": pane_value(&pane), "untrusted": untrusted }))
}

/// `phux_run` — run a command in the pane named by the selector.
async fn phux_run(args: &Value) -> Result<Value, ToolError> {
    strict_object(
        args,
        &["target", "command", "timeout_secs", "force", "socket"],
        &["target", "command"],
    )?;
    let target = crate::cli_adapter::bounded_string(args, "target", true)?.unwrap_or_default();
    let command = crate::cli_adapter::bounded_string(args, "command", true)?.unwrap_or_default();
    let timeout_secs =
        crate::tools::bounded_timeout_secs(args, Some(RUN_DEFAULT_TIMEOUT_SECS))?;
    let mut argv = vec![
        "run".to_owned(),
        "--json".to_owned(),
        "--timeout".to_owned(),
        timeout_secs.to_string(),
    ];
    if bool_arg(args, "force").unwrap_or(false) {
        argv.push("--force".to_owned());
    }
    crate::cli_adapter::push_socket(&mut argv, args)?;
    argv.extend([target, command]);
    // A failing command is a successful call reporting its `exit_code`.
    crate::cli_adapter::CliAdapter::for_residue("phux_run")?
        .run_json_mirrored_exit(argv, Duration::from_secs(timeout_secs.saturating_add(5)))
        .await
}

/// Default `phux_run` timeout, matching `phux run`'s.
const RUN_DEFAULT_TIMEOUT_SECS: u64 = 600;
