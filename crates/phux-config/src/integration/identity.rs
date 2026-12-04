//! The checks that keep a native session identity safe to resume: the
//! resume arguments and the program they reach.

use std::path::Path;

use super::{
    IntegrationError, IntegrationLaunch, IntegrationSessionIdentity, MAX_RESUME_ARG_BYTES,
    MAX_RESUME_ARGS, PLUGIN_ROOT_PLACEHOLDER, SESSION_ID_PLACEHOLDER, invalid,
};

pub(super) fn validate_identity_args(
    id: &str,
    path: &Path,
    field: &str,
    args: &[String],
) -> Result<(), IntegrationError> {
    if args.is_empty() || args.len() > MAX_RESUME_ARGS {
        return Err(invalid(
            path,
            id,
            &format!("`{field}` must contain 1..={MAX_RESUME_ARGS} elements"),
        ));
    }
    if args
        .iter()
        .any(|arg| arg.is_empty() || arg.len() > MAX_RESUME_ARG_BYTES)
    {
        return Err(invalid(
            path,
            id,
            &format!(
                "`{field}` elements must contain \
             1..={MAX_RESUME_ARG_BYTES} bytes"
            ),
        ));
    }
    if args
        .iter()
        .filter(|arg| arg.as_str() == SESSION_ID_PLACEHOLDER)
        .count()
        != 1
        || args
            .iter()
            .any(|arg| arg != SESSION_ID_PLACEHOLDER && arg.contains(SESSION_ID_PLACEHOLDER))
    {
        return Err(invalid(
            path,
            id,
            &format!(
                "`{field}` must contain exactly one \
             standalone `{SESSION_ID_PLACEHOLDER}` argument"
            ),
        ));
    }
    Ok(())
}

pub(super) fn validate_identity_execution(
    id: &str,
    path: &Path,
    launch: &IntegrationLaunch,
    session: &IntegrationSessionIdentity,
) -> Result<(), IntegrationError> {
    if !session.supports_native_restore() {
        return Ok(());
    }
    let program = launch.command.first().map_or("", String::as_str);
    let basename = program
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(program)
        .to_ascii_lowercase();
    let shell = matches!(
        basename.as_str(),
        "sh" | "bash"
            | "dash"
            | "zsh"
            | "ksh"
            | "fish"
            | "pwsh"
            | "powershell"
            | "powershell.exe"
            | "cmd"
            | "cmd.exe"
    );
    let fixed_shell_source = shell
        && launch.command.get(1).is_some_and(|source| {
            source
                .strip_prefix(PLUGIN_ROOT_PLACEHOLDER)
                .is_some_and(|relative| relative.starts_with(['/', '\\']) && relative.len() > 1)
        });
    let unbounded_interpreter = matches!(
        basename.as_str(),
        "python"
            | "python3"
            | "python.exe"
            | "node"
            | "node.exe"
            | "deno"
            | "bun"
            | "ruby"
            | "perl"
            | "lua"
            | "php"
            | "osascript"
            | "env"
            | "busybox"
    );
    if (shell && !fixed_shell_source) || unbounded_interpreter {
        return Err(invalid(
            path,
            id,
            &format!(
                "native session identity must not be \
             exposed to interpreter or evaluator source in {}",
                phux_protocol::text::quoted(program)
            ),
        ));
    }
    Ok(())
}
