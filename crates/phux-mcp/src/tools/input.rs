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
    let quiet = quiet_args(args)?;
    let target = resolve_kinded(&socket, &selector, true).await?;
    target.require_terminal("phux_send_keys", Verb::SendKeys)?;
    let sent = match quiet {
        Some((quiet, timeout)) => {
            phux_client::send_keys::send_when_quiet(&socket, &target.id, &keys, quiet, timeout)
                .await
        }
        None => phux_client::send_keys::send_counted(&socket, &target.id, &keys)
            .await
            .map(QuietSend::Sent),
    };
    quiet_sent(&target, "phux_send_keys", Verb::SendKeys, &socket, sent).await?;
    let pane = target.id;
    Ok(json!({ "sent": true, "pane": pane_value(&pane) }))
}

/// `phux_paste` — one paste event into the pane named by the selector;
/// trusted by default, as `phux paste`; `submit` adds Enter to the same input.
async fn phux_paste(args: &Value) -> Result<Value, ToolError> {
    strict_object(
        args,
        &["target", "text", "untrusted", "submit", "when_quiet", "timeout", "socket"],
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
    let quiet = quiet_args(args)?;
    let target = resolve_kinded(&socket, &selector, true).await?;
    target.require_terminal("phux_paste", Verb::Paste)?;
    let (pane, data) = (&target.id, text.into_bytes());
    let sent = match quiet {
        _ if bool_arg(args, "submit").unwrap_or(false) => {
            phux_client::send_keys::paste_submit(&socket, pane, data, trust, quiet).await
        }
        Some((quiet, timeout)) => {
            phux_client::send_keys::paste_when_quiet(&socket, pane, data, trust, quiet, timeout)
                .await
        }
        None => phux_client::send_keys::paste_to(&socket, pane.clone(), data, trust)
            .await
            .map(|()| QuietSend::Sent(1))
            .map_err(|error| SendFailure { delivered: 0, error }),
    };
    quiet_sent(&target, "phux_paste", Verb::Paste, &socket, sent).await?;
    let pane = target.id;
    Ok(json!({ "sent": true, "pane": pane_value(&pane), "untrusted": untrusted }))
}

/// `when_quiet` and `timeout` in seconds, as `--when-quiet` and
/// `--timeout`; `None` without `when_quiet`.
fn quiet_args(args: &Value) -> Result<Option<(Duration, Duration)>, ToolError> {
    let secs = |key: &str| {
        args.get(key)
            .map(|value| {
                value
                    .as_f64()
                    .and_then(|secs| Duration::try_from_secs_f64(secs).ok())
                    .filter(|secs| {
                        !secs.is_zero() && *secs <= Duration::from_secs(crate::tools::MAX_TIMEOUT_SECS)
                    })
                    .ok_or_else(|| {
                        ToolError::new(format!(
                            "`{key}` must be a number of seconds above 0, at most {}",
                            crate::tools::MAX_TIMEOUT_SECS
                        ))
                    })
            })
            .transpose()
    };
    match (secs("when_quiet")?, secs("timeout")?) {
        (Some(quiet), timeout) => Ok(Some((
            quiet,
            timeout.unwrap_or(phux_client::send_keys::DEFAULT_QUIET_TIMEOUT),
        ))),
        (None, Some(_)) => Err(ToolError::new("`timeout` needs `when_quiet`")),
        (None, None) => Ok(None),
    }
}

/// A send's outcome as a tool reports it: written, a transport or pane
/// refusal, or what wrote nothing while someone typed, the CLI's
/// `timed_out` (124) or `server_too_old` (2) document.
async fn quiet_sent(
    target: &Target,
    tool: &str,
    verb: Verb,
    socket: &Path,
    sent: Result<QuietSend, SendFailure>,
) -> Result<(), ToolError> {
    match sent {
        Ok(QuietSend::Sent(_)) => Ok(()),
        Ok(other) => {
            let (refusal, exit) = other.refusal(&target.id, 0);
            Err(refusal_error(&refusal, exit))
        }
        Err(failure) => Err(target.refused(tool, verb, socket, failure.error).await),
    }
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
