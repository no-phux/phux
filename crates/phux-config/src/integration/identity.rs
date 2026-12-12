//! A native session identity: the checks that keep it safe to resume, and
//! the resume, fresh and fork argv built from it.

use std::path::Path;

use super::{
    IntegrationError, IntegrationLaunch, IntegrationSessionIdentity, MAX_RESUME_ARG_BYTES,
    MAX_RESUME_ARGS, MAX_RESUME_ARGV_BYTES, PLUGIN_ROOT_PLACEHOLDER, SESSION_ID_PLACEHOLDER,
    SessionIdentityMode, SessionRestoreMode, SessionResumeError, invalid,
    validate_native_session_id,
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

impl IntegrationSessionIdentity {
    /// Whether this policy can reconstruct a provider-native session.
    #[must_use]
    pub const fn supports_native_restore(&self) -> bool {
        matches!(self.mode, SessionIdentityMode::NativeOrPhux)
            && matches!(self.restore, SessionRestoreMode::ExternalCli)
            && self.resume_args.is_some()
    }

    /// Whether the provider also accepts a caller-supplied fresh identity.
    #[must_use]
    pub const fn supports_native_fresh(&self) -> bool {
        self.supports_native_restore() && self.fresh_args.is_some()
    }

    /// Whether the provider can fork a session into a new one.
    #[must_use]
    pub const fn supports_native_fork(&self) -> bool {
        self.supports_native_restore() && self.fork_args.is_some()
    }

    /// Append this policy's resume arguments to `launch_argv`, substituting
    /// the session placeholder without shell evaluation.
    ///
    /// # Errors
    ///
    /// When the policy is not natively restorable, the identity fails
    /// [`validate_native_session_id`], or the argv exceeds its byte budget.
    pub fn resume_argv(
        &self,
        launch_argv: &[String],
        native_id: &str,
    ) -> Result<Vec<String>, SessionResumeError> {
        if !self.supports_native_restore() {
            return Err(SessionResumeError::Unsupported);
        }
        append_identity_args(
            launch_argv,
            self.resume_args
                .as_deref()
                .ok_or(SessionResumeError::Unsupported)?,
            native_id,
        )
    }

    /// Append the provider's fresh-session identity arguments.
    ///
    /// # Errors
    ///
    /// As [`Self::resume_argv`], for `fresh_args`.
    pub fn fresh_argv(
        &self,
        launch_argv: &[String],
        native_id: &str,
    ) -> Result<Vec<String>, SessionResumeError> {
        if !self.supports_native_fresh() {
            return Err(SessionResumeError::Unsupported);
        }
        append_identity_args(
            launch_argv,
            self.fresh_args
                .as_deref()
                .ok_or(SessionResumeError::Unsupported)?,
            native_id,
        )
    }

    /// Append the provider's fork arguments for the session `native_id`.
    ///
    /// # Errors
    ///
    /// As [`Self::resume_argv`], for `fork_args`.
    pub fn fork_argv(
        &self,
        launch_argv: &[String],
        native_id: &str,
    ) -> Result<Vec<String>, SessionResumeError> {
        if !self.supports_native_fork() {
            return Err(SessionResumeError::Unsupported);
        }
        append_identity_args(
            launch_argv,
            self.fork_args
                .as_deref()
                .ok_or(SessionResumeError::Unsupported)?,
            native_id,
        )
    }
}

fn append_identity_args(
    launch_argv: &[String],
    identity_args: &[String],
    native_id: &str,
) -> Result<Vec<String>, SessionResumeError> {
    validate_native_session_id(native_id)?;
    let mut argv = Vec::with_capacity(launch_argv.len() + identity_args.len());
    argv.extend_from_slice(launch_argv);
    argv.extend(identity_args.iter().map(|arg| {
        if arg == SESSION_ID_PLACEHOLDER {
            native_id.to_owned()
        } else {
            arg.clone()
        }
    }));
    let bytes = argv.iter().try_fold(0usize, |total, arg| {
        total.checked_add(arg.len()).and_then(|n| n.checked_add(1))
    });
    if bytes.is_none_or(|bytes| bytes > MAX_RESUME_ARGV_BYTES) {
        return Err(SessionResumeError::ArgvTooLarge);
    }
    Ok(argv)
}
