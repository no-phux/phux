/// `phux_send_keys` — send input to the pane named by the selector.
async fn phux_send_keys(args: &Value) -> Result<Value, ToolError> {
    let request: document::SendKeysRequest = crate::cli_tools::typed_args(args)?;
    let socket = socket_field(request.socket.as_deref())?;
    let selector = parse_selector(&request.target)?;
    let keys = request.keys;
    if let Err(err) = phux_client::send_keys::check_keys(&keys) {
        return Err(ToolError::new(format!(
            "key {} ('{}') is not a key: {}; nothing was sent",
            err.index.saturating_add(1),
            err.spec,
            err.reason
        )));
    }
    let quiet = quiet_window(request.when_quiet, request.timeout)?;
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
    let events = quiet_sent(&target, "phux_send_keys", Verb::SendKeys, &socket, sent).await?;
    Ok(json!(SentDocument::new(std::slice::from_ref(&target.id), events)))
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
    let events = quiet_sent(&target, "phux_paste", Verb::Paste, &socket, sent).await?;
    Ok(json!(PastedDocument {
        sent: SentDocument::new(std::slice::from_ref(&target.id), events),
        untrusted
    }))
}

/// `when_quiet` and `timeout` in seconds, as `--when-quiet` and
/// `--timeout`; `None` without `when_quiet`.
fn quiet_args(args: &Value) -> Result<Option<(Duration, Duration)>, ToolError> {
    let secs = |key: &str| {
        args.get(key)
            .map(|value| value.as_f64().ok_or_else(|| quiet_range_error(key)))
            .transpose()
    };
    quiet_window(secs("when_quiet")?, secs("timeout")?)
}

/// [`quiet_args`] once its values are numbers.
fn quiet_window(
    when_quiet: Option<f64>,
    timeout: Option<f64>,
) -> Result<Option<(Duration, Duration)>, ToolError> {
    let secs = |key: &str, secs: Option<f64>| {
        secs.map(|secs| {
            Duration::try_from_secs_f64(secs)
                .ok()
                .filter(|secs| {
                    !secs.is_zero() && *secs <= Duration::from_secs(crate::tools::MAX_TIMEOUT_SECS)
                })
                .ok_or_else(|| quiet_range_error(key))
        })
        .transpose()
    };
    match (secs("when_quiet", when_quiet)?, secs("timeout", timeout)?) {
        (Some(quiet), timeout) => Ok(Some((
            quiet,
            timeout.unwrap_or(phux_client::send_keys::DEFAULT_QUIET_TIMEOUT),
        ))),
        (None, Some(_)) => Err(ToolError::new("`timeout` needs `when_quiet`")),
        (None, None) => Ok(None),
    }
}

fn quiet_range_error(key: &str) -> ToolError {
    ToolError::new(format!(
        "`{key}` must be a number of seconds above 0, at most {}",
        crate::tools::MAX_TIMEOUT_SECS
    ))
}

/// A send's outcome as a tool reports it: the events written, a transport or pane
/// refusal, or what wrote nothing while someone typed, the CLI's
/// `timed_out` (124) or `server_too_old` (2) document.
async fn quiet_sent(
    target: &Target,
    tool: &str,
    verb: Verb,
    socket: &Path,
    sent: Result<QuietSend, SendFailure>,
) -> Result<usize, ToolError> {
    match sent {
        Ok(QuietSend::Sent(events)) => Ok(events),
        Ok(other) => {
            let (refusal, exit) = other.refusal(&target.id, 0);
            Err(refusal_error(&refusal, exit))
        }
        Err(failure) => Err(target.refused(tool, verb, socket, failure.error).await),
    }
}

/// `phux_run` — run a command in the pane named by the selector.
async fn phux_run(args: &Value) -> Result<Value, ToolError> {
    crate::cli_inputs::strict(args, &run_schema())?;
    let timeout_secs =
        crate::tools::bounded_timeout_secs(args, Some(RUN_DEFAULT_TIMEOUT_SECS))?;
    let mut args = args.clone();
    args["timeout_secs"] = json!(timeout_secs);
    // A failing command is a successful call reporting its `exit_code`.
    crate::cli_adapter::CliAdapter::for_residue("phux_run")?
        .run_json_mirrored_exit(
            crate::cli_inputs::argv("phux_run", &args),
            Duration::from_secs(timeout_secs.saturating_add(5)),
        )
        .await
}

/// Default `phux_run` timeout, matching `phux run`'s.
const RUN_DEFAULT_TIMEOUT_SECS: u64 = 600;
