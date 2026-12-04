//! Agent integration templates (`integrations/<id>.toml`): the
//! launchable agents a plugin ships.
//!
//! What the launcher needs is modeled (`id`, `display_name`, `kind`,
//! `[launch]`, `[acp]`, `[session_identity]`, `[agent_identity]`); other keys are
//! ignored, not rejected, so the package format can grow.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Placeholder for the owning plugin's root in a `[launch] command`,
/// substituted per argv element (never shell-evaluated).
pub const PLUGIN_ROOT_PLACEHOLDER: &str = "${PHUX_PLUGIN_ROOT}";

/// Placeholder replaced with a provider-native session identity when an
/// integration is resumed. Replacement is per argv element; it is never
/// evaluated by a shell.
pub const SESSION_ID_PLACEHOLDER: &str = "${PHUX_AGENT_SESSION_ID}";

/// Maximum UTF-8 byte length of a provider-native session identity.
pub const MAX_SESSION_ID_BYTES: usize = 1_024;

const MAX_RESUME_ARGS: usize = 16;
const MAX_RESUME_ARG_BYTES: usize = 4_096;
const MAX_RESUME_ARGV_BYTES: usize = 16 * 1_024;
const MAX_REQUIRED_EXECUTABLES: usize = 16;
const MAX_EXECUTABLE_NAME_BYTES: usize = 255;

/// A parsed agent integration template (`integrations/<id>.toml`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntegrationTemplate {
    /// Stable integration id (the `phux launch <id>` name).
    pub id: String,
    /// Human-readable display name, when declared.
    pub display_name: Option<String>,
    /// Open-vocabulary kind slug (e.g. `terminal-agent`), when declared.
    pub kind: Option<String>,
    /// The `[launch]` command; without one the template is not launchable.
    pub launch: Option<IntegrationLaunch>,
    /// Explicit SDK/API execution, never inferred from terminal argv or kind.
    pub native: Option<IntegrationNativeLaunch>,
    /// Canonical path the template was loaded from.
    pub template_path: PathBuf,
    /// Provider-native session identity and restore policy, when declared.
    pub session_identity: Option<IntegrationSessionIdentity>,
    /// The launched agent's self-declared identity, when declared.
    pub agent_identity: Option<IntegrationAgentIdentity>,
}

/// A template's `[agent_identity]`: the identity the launched program
/// declares.
///
/// Its `kind` is the detection slug (`claude`), not the
/// template's package category, so `phux agent start --kind` can find the
/// integration that launches it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntegrationAgentIdentity {
    /// Default agent name the launch wrapper declares, when present.
    pub name: Option<String>,
    /// Detection-manifest kind slug the agent identifies as, when present.
    pub kind: Option<String>,
}

/// The `[launch]` section: the argv to spawn and where to run it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntegrationLaunch {
    /// Command argv, non-empty; may contain [`PLUGIN_ROOT_PLACEHOLDER`].
    pub command: Vec<String>,
    /// Executables that must be on `PATH` for the launch to be offered.
    pub required_executables: Vec<String>,
    /// Directory the launched program runs in.
    pub working_directory: LaunchWorkingDirectory,
}

/// Provider transport used by a declared native launch.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum NativeBackend {
    /// Official Agent Client Protocol Rust SDK.
    #[default]
    Acp,
}

impl NativeBackend {
    /// Stable transport name used by the native host.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Acp => "acp",
        }
    }
}

/// A template's `[acp]` declaration. It selects actual API execution;
/// terminal launch settings do not establish native control capabilities.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntegrationNativeLaunch {
    /// SDK transport, selected explicitly by the template.
    pub backend: NativeBackend,
    /// Harness slug carried by the structured `AgentSession`.
    pub provider: String,
    /// Native executable argv, prerequisites, and working-directory policy.
    pub launch: IntegrationLaunch,
    /// Where the provider's installer puts `command[0]` when it is not on
    /// `PATH` (`~/` is the home directory). Declaring any pins the program
    /// to the absolute path that runs; see [`IntegrationNativeLaunch::pin_program`].
    pub install_paths: Vec<String>,
    /// Arguments that, after the ACP program, start the provider's
    /// interactive sign-in (`["auth", "login"]`); empty when it has none.
    pub auth_args: Vec<String>,
}

impl IntegrationNativeLaunch {
    /// With `install_paths` declared, rewrite `command[0]` and its
    /// `required_executables` entry to the absolute, canonical program this
    /// host runs: the first `command[0]` on `path`, else the first executable
    /// install path under `home`. Unchanged when none is declared or found.
    pub fn pin_program(&mut self, path: Option<&std::ffi::OsStr>, home: Option<&std::ffi::OsStr>) {
        if self.install_paths.is_empty() {
            return;
        }
        let program = self.launch.command[0].clone();
        let Some(pinned) = locate_program(&program, &self.install_paths, path, home) else {
            return;
        };
        let pinned = pinned.to_string_lossy().into_owned();
        for slot in std::iter::once(&mut self.launch.command[0])
            .chain(self.launch.required_executables.iter_mut())
        {
            if *slot == program {
                slot.clone_from(&pinned);
            }
        }
    }
}

/// `program` on `path`, else the first executable of `install_paths`
/// (`~/` expanded against `home`), canonicalized. Never a login shell.
#[must_use]
pub fn locate_program(
    program: &str,
    install_paths: &[String],
    path: Option<&std::ffi::OsStr>,
    home: Option<&std::ffi::OsStr>,
) -> Option<PathBuf> {
    let on_path = path.and_then(|path| {
        std::env::split_paths(path)
            .map(|dir| dir.join(program))
            .find(|candidate| crate::is_executable(candidate))
            .and_then(|candidate| candidate.canonicalize().ok())
    });
    on_path.or_else(|| {
        install_paths.iter().find_map(|install| {
            let installed = match install.strip_prefix("~/") {
                Some(rest) => Path::new(home?).join(rest),
                None => PathBuf::from(install),
            };
            crate::is_executable(&installed)
                .then(|| installed.canonicalize().ok())
                .flatten()
        })
    })
}

/// A template's `[session_identity]` policy; natively restorable only with
/// structured `resume_args`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntegrationSessionIdentity {
    /// Provider-native identity, or only the phux session.
    pub mode: SessionIdentityMode,
    /// Name of the environment variable carrying the opaque native identity.
    pub native_env: String,
    /// Mechanism used to reconstruct the process after restart.
    pub restore: SessionRestoreMode,
    /// Structured arguments appended to the launch command on native resume.
    pub resume_args: Option<Vec<String>>,
    /// Structured arguments that set a caller-supplied identity on a fresh
    /// session, for providers that accept one.
    pub fresh_args: Option<Vec<String>>,
}

/// Source policy for an integration's durable session identity.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum SessionIdentityMode {
    /// Prefer a provider-native identity when supplied.
    NativeOrPhux,
    /// The integration has no provider-native resume mechanism.
    Phux,
}

/// Restore mechanism declared by an integration template.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum SessionRestoreMode {
    /// Invoke the external agent CLI with structured resume arguments.
    ExternalCli,
    /// Recreate only the surrounding phux session.
    PhuxSession,
}

/// Failure to apply a provider-native identity to a launch argv.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum SessionResumeError {
    /// The template does not opt into provider-native restore.
    #[error("integration does not declare provider-native resume arguments")]
    Unsupported,
    /// The supplied provider identity is unsafe or exceeds its bound.
    #[error("invalid provider-native session identity: {0}")]
    InvalidIdentity(String),
    /// Placeholder expansion would exceed the bounded argv budget.
    #[error("expanded resume argv exceeds {MAX_RESUME_ARGV_BYTES} bytes")]
    ArgvTooLarge,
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

/// Where a launched integration's program runs.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum LaunchWorkingDirectory {
    /// The directory `phux launch` was invoked from (default).
    #[default]
    Workspace,
    /// The owning plugin's root directory.
    #[serde(rename = "plugin-root")]
    PluginRoot,
}

/// Error raised while reading or validating an integration template.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum IntegrationError {
    /// I/O failure while reading the template.
    #[error("integration template io: {0}")]
    Io(#[from] std::io::Error),
    /// TOML parse failure.
    #[error("{}: {message}", path.display())]
    Parse {
        /// Template path.
        path: PathBuf,
        /// Parse message.
        message: String,
    },
    /// Schema validation failure after TOML parsing.
    #[error("{0}")]
    Invalid(String),
}

#[derive(Debug, Deserialize)]
struct RawTemplate {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    launch: Option<RawLaunch>,
    #[serde(default)]
    #[serde(rename = "acp")]
    native: Option<RawNativeLaunch>,
    #[serde(default, rename = "native")]
    legacy_native: Option<toml::Value>,
    #[serde(default)]
    session_identity: Option<RawSessionIdentity>,
    #[serde(default)]
    agent_identity: Option<RawAgentIdentity>,
}

#[derive(Debug, Deserialize)]
struct RawAgentIdentity {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    kind: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawLaunch {
    #[serde(default)]
    command: Vec<String>,
    #[serde(default)]
    required_executables: Vec<String>,
    #[serde(default)]
    working_directory: LaunchWorkingDirectory,
}

#[derive(Debug, Deserialize)]
struct RawNativeLaunch {
    #[serde(default)]
    backend: NativeBackend,
    provider: String,
    #[serde(default)]
    install_paths: Vec<String>,
    #[serde(default)]
    auth_args: Vec<String>,
    #[serde(flatten)]
    launch: RawLaunch,
}

#[derive(Debug, Deserialize)]
struct RawSessionIdentity {
    mode: SessionIdentityMode,
    native_env: String,
    restore: SessionRestoreMode,
    #[serde(default)]
    resume_args: Option<Vec<String>>,
    #[serde(default)]
    fresh_args: Option<Vec<String>>,
}

/// Load and validate an integration template from `path`.
///
/// # Errors
///
/// When the file cannot be read or parsed, or violates the template schema.
pub fn load_integration_template(path: &Path) -> Result<IntegrationTemplate, IntegrationError> {
    let text = std::fs::read_to_string(path)?;
    parse_integration_template(&text, path)
}

/// Parse and validate a template from `text`, attributing errors to `path`.
pub fn parse_integration_template(
    text: &str,
    path: &Path,
) -> Result<IntegrationTemplate, IntegrationError> {
    let raw: RawTemplate = toml::from_str(text).map_err(|err| IntegrationError::Parse {
        path: path.to_path_buf(),
        message: err.message().to_owned(),
    })?;

    if raw.legacy_native.is_some() {
        return Err(IntegrationError::Invalid(
            "legacy [native] backends are unsupported; declare [acp] with an explicit ACP argv"
                .into(),
        ));
    }

    let id = raw
        .id
        .map(|id| id.trim().to_owned())
        .filter(|id| !id.is_empty())
        .ok_or_else(|| {
            IntegrationError::Invalid(format!(
                "{}: integration template is missing a non-empty `id`",
                path.display()
            ))
        })?;

    let launch = raw
        .launch
        .map(|raw_launch| build_launch(&id, path, raw_launch))
        .transpose()?;
    let native = raw
        .native
        .map(|native| {
            let provider = native.provider.trim().to_owned();
            if provider.is_empty()
                || provider.len() > 32
                || !provider
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
            {
                return Err(invalid(
                    path,
                    &id,
                    "`[acp] provider` must be a harness slug",
                ));
            }
            let launch = build_acp_launch(&id, path, native.launch)?;
            validate_acp_extras(&id, path, &launch, &native.install_paths, &native.auth_args)?;
            Ok(IntegrationNativeLaunch {
                backend: native.backend,
                provider,
                launch,
                install_paths: native.install_paths,
                auth_args: native.auth_args,
            })
        })
        .transpose()?;
    let session_identity = raw
        .session_identity
        .map(|raw_session| build_session_identity(&id, path, raw_session))
        .transpose()?;
    if let (Some(launch), Some(session)) = (&launch, &session_identity) {
        validate_identity_execution(&id, path, launch, session)?;
    }

    Ok(IntegrationTemplate {
        id,
        display_name: raw.display_name.as_deref().and_then(trim_optional),
        kind: raw.kind.as_deref().and_then(trim_optional),
        launch,
        native,
        session_identity,
        template_path: path.to_path_buf(),
        agent_identity: raw
            .agent_identity
            .map(|raw_identity| IntegrationAgentIdentity {
                name: raw_identity.name.as_deref().and_then(trim_optional),
                kind: raw_identity.kind.as_deref().and_then(trim_optional),
            }),
    })
}

fn invalid(path: &Path, id: &str, message: &str) -> IntegrationError {
    IntegrationError::Invalid(format!("{}: integration {id:?} {message}", path.display()))
}

fn build_launch(
    id: &str,
    path: &Path,
    raw: RawLaunch,
) -> Result<IntegrationLaunch, IntegrationError> {
    if raw.command.is_empty() {
        return Err(invalid(
            path,
            id,
            "`[launch] command` must be a non-empty argv",
        ));
    }
    if raw.command[0].trim().is_empty() {
        return Err(invalid(
            path,
            id,
            "`[launch] command[0]` (the program) must not be blank",
        ));
    }
    validate_required_executables(id, path, &raw.required_executables)?;
    Ok(IntegrationLaunch {
        command: raw.command,
        required_executables: raw.required_executables,
        working_directory: raw.working_directory,
    })
}

fn build_acp_launch(
    id: &str,
    path: &Path,
    raw: RawLaunch,
) -> Result<IntegrationLaunch, IntegrationError> {
    if raw.command.len() > 128
        || raw
            .command
            .iter()
            .any(|arg| arg.len() > 4096 || arg.contains('\0'))
        || raw.command.iter().map(String::len).sum::<usize>() > 16 * 1024
    {
        return Err(invalid(
            path,
            id,
            "[acp] command exceeds bounded executable argv",
        ));
    }
    let mut launch = build_launch(id, path, raw)?;
    let program = &launch.command[0];
    if !program.contains(['/', '\\']) && !launch.required_executables.contains(program) {
        launch.required_executables.push(program.clone());
        validate_required_executables(id, path, &launch.required_executables)?;
    }
    Ok(launch)
}
/// `[acp] install_paths` are absolute or `~/` paths for a bare program;
/// `[acp] auth_args` are bounded plain arguments.
fn validate_acp_extras(
    id: &str,
    path: &Path,
    launch: &IntegrationLaunch,
    install_paths: &[String],
    auth_args: &[String],
) -> Result<(), IntegrationError> {
    let bad_arg = |arg: &String| arg.is_empty() || arg.len() > 4096 || arg.contains('\0');
    if install_paths.len() > 8
        || install_paths.iter().any(|install| {
            bad_arg(install) || !(install.starts_with('/') || install.starts_with("~/"))
        })
        || (!install_paths.is_empty() && launch.command[0].contains(['/', '\\']))
    {
        return Err(invalid(
            path,
            id,
            "`[acp] install_paths` must be at most 8 absolute or `~/` paths for a bare `command[0]`",
        ));
    }
    if auth_args.len() > MAX_RESUME_ARGS || auth_args.iter().any(bad_arg) {
        return Err(invalid(
            path,
            id,
            &format!("`[acp] auth_args` must be at most {MAX_RESUME_ARGS} non-empty arguments"),
        ));
    }
    Ok(())
}

fn validate_required_executables(
    id: &str,
    path: &Path,
    executables: &[String],
) -> Result<(), IntegrationError> {
    let invalid_count = executables.len() > MAX_REQUIRED_EXECUTABLES;
    let invalid_name = executables.iter().any(|name| {
        name.is_empty()
            || name.trim() != name
            || name.len() > MAX_EXECUTABLE_NAME_BYTES
            || name.contains(['/', '\\'])
    });
    if invalid_count || invalid_name {
        return Err(invalid(
            path,
            id,
            &format!(
                "`[launch] required_executables` must contain at most \
             {MAX_REQUIRED_EXECUTABLES} non-empty PATH executable names of at most \
             {MAX_EXECUTABLE_NAME_BYTES} bytes"
            ),
        ));
    }
    Ok(())
}

fn build_session_identity(
    id: &str,
    path: &Path,
    raw: RawSessionIdentity,
) -> Result<IntegrationSessionIdentity, IntegrationError> {
    let native_env = raw.native_env.trim();
    if native_env.len() > 128
        || !valid_env_name(native_env)
        || !native_env.starts_with("PHUX_")
        || !native_env.ends_with("_SESSION_ID")
    {
        return Err(invalid(
            path,
            id,
            "`[session_identity] native_env` must be a \
             dedicated PHUX_*_SESSION_ID name",
        ));
    }
    if raw.resume_args.is_some()
        && (!matches!(raw.mode, SessionIdentityMode::NativeOrPhux)
            || !matches!(raw.restore, SessionRestoreMode::ExternalCli))
    {
        return Err(invalid(
            path,
            id,
            "`resume_args` requires mode \
             `native-or-phux` and restore `external-cli`",
        ));
    }
    if raw.fresh_args.is_some() && raw.resume_args.is_none() {
        return Err(invalid(path, id, "`fresh_args` requires `resume_args`"));
    }
    if let Some(args) = &raw.resume_args {
        validate_identity_args(id, path, "resume_args", args)?;
    }
    if let Some(args) = &raw.fresh_args {
        validate_identity_args(id, path, "fresh_args", args)?;
    }
    Ok(IntegrationSessionIdentity {
        mode: raw.mode,
        native_env: native_env.to_owned(),
        restore: raw.restore,
        resume_args: raw.resume_args,
        fresh_args: raw.fresh_args,
    })
}

fn validate_identity_args(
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
             standalone {SESSION_ID_PLACEHOLDER:?} argument"
            ),
        ));
    }
    Ok(())
}

fn validate_identity_execution(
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
             exposed to interpreter or evaluator source in {program:?}"
            ),
        ));
    }
    Ok(())
}

fn valid_env_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    matches!(bytes.next(), Some(b'A'..=b'Z' | b'a'..=b'z' | b'_'))
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// Validate one opaque provider-native session identity.
///
/// # Errors
///
/// Returns an error when the value is empty, padded, option-shaped, contains
/// control characters, or exceeds [`MAX_SESSION_ID_BYTES`].
pub fn validate_native_session_id(native_id: &str) -> Result<(), SessionResumeError> {
    if native_id.is_empty() {
        return Err(SessionResumeError::InvalidIdentity(
            "value must not be empty".to_owned(),
        ));
    }
    if native_id.len() > MAX_SESSION_ID_BYTES {
        return Err(SessionResumeError::InvalidIdentity(format!(
            "value exceeds {MAX_SESSION_ID_BYTES} UTF-8 bytes"
        )));
    }
    if native_id.trim() != native_id {
        return Err(SessionResumeError::InvalidIdentity(
            "value must not have leading or trailing whitespace".to_owned(),
        ));
    }
    if native_id.starts_with('-') {
        return Err(SessionResumeError::InvalidIdentity(
            "value must not begin with '-'".to_owned(),
        ));
    }
    if native_id.chars().any(char::is_control) {
        return Err(SessionResumeError::InvalidIdentity(
            "value must not contain control characters".to_owned(),
        ));
    }
    Ok(())
}

fn trim_optional(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

/// Expand a launch `command` into a spawnable argv: every
/// [`PLUGIN_ROOT_PLACEHOLDER`] occurrence is replaced with `plugin_root`,
/// then `extra_args` are appended verbatim.
///
/// This is a pure, per-element string substitution — no shell, no globbing,
/// no word-splitting — so a template value that embeds the placeholder
/// stays a single argv element and untrusted content cannot inject extra
/// arguments or commands.
#[must_use]
pub fn expand_launch_argv(
    command: &[String],
    plugin_root: &Path,
    extra_args: &[String],
) -> Vec<String> {
    let root = plugin_root.display().to_string();
    let mut argv: Vec<String> = command
        .iter()
        .map(|part| part.replace(PLUGIN_ROOT_PLACEHOLDER, &root))
        .collect();
    argv.extend(extra_args.iter().cloned());
    argv
}

#[cfg(test)]
mod tests;
