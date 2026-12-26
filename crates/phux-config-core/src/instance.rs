//! Instance isolation: profile-scoped runtime and state locations.
//!
//! Every phux process (daemon, CLI verb, MCP adapter) agrees on *which* phux
//! it is talking to by resolving a **profile** here. The profile scopes the
//! socket directory and the state directory, so a development build never
//! adopts or corrupts the production build's socket and logs. Resolution is
//! automatic: isolation that depends on remembering an environment variable
//! fails the one time it is forgotten.

use std::path::{Path, PathBuf};

/// The profile name reserved for the user's day-to-day installation.
///
/// Stored unsuffixed on disk (`/tmp/phux-$USER`, `$XDG_STATE_HOME/phux`) so
/// upgrading into a profile-aware build does not strand the paths a previous
/// release already created.
pub const DEFAULT_PROFILE: &str = "default";

/// The profile a build that is not a released artifact resolves to.
pub const DEV_PROFILE: &str = "dev";

/// Resolve the active profile name.
///
/// Precedence:
/// 1. `$PHUX_PROFILE` when set to a non-empty value — the explicit override
///    used by the repo's dev shell, the test harness, and anyone running more
///    than two instances on one machine;
/// 2. [`DEV_PROFILE`] when this executable is not a released artifact (see
///    [`is_dev_build`]);
/// 3. [`DEFAULT_PROFILE`].
#[must_use]
pub fn profile() -> String {
    if let Some(raw) = std::env::var_os("PHUX_PROFILE") {
        let name = raw.to_string_lossy().trim().to_owned();
        if !name.is_empty() {
            return sanitize_profile(&name);
        }
    }
    if is_dev_build() {
        return DEV_PROFILE.to_owned();
    }
    DEFAULT_PROFILE.to_owned()
}

/// Whether the active profile is the day-to-day installation.
#[must_use]
pub fn is_default_profile() -> bool {
    profile() == DEFAULT_PROFILE
}

/// Reduce a profile name to characters that are safe in a path segment.
///
/// A profile reaches a directory name, so a value carrying `/` or `..` would
/// escape the runtime root. Anything outside `[A-Za-z0-9._-]` collapses to
/// `-`, and an empty result falls back to [`DEV_PROFILE`] rather than to
/// [`DEFAULT_PROFILE`]: a caller who asked for a *named* instance and got a
/// silently unusable name must not be aliased onto production.
fn sanitize_profile(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches(['.', '-']).to_owned();
    if trimmed.is_empty() {
        DEV_PROFILE.to_owned()
    } else {
        trimmed
    }
}

/// Which kind of build this executable is, for the dev/production boundary.
///
/// Profiles keep a dev build's *default* paths apart, but an explicit
/// `--socket`, `PHUX_SOCKET`, `PHUX_PROFILE=default`, or a dev binary copied
/// over the installed one all walk straight past a default. [`BuildKind`] is
/// what the hard guards key on instead ([`crate::socket::refuse_dev_on_production`]
/// and the server's upgrade check): a [`BuildKind::Dev`] process never
/// connects to, binds, or becomes the day-to-day server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildKind {
    /// A distributed artifact: stamped `PHUX_RELEASE_ARTIFACT=1` at compile
    /// time by `packaging/build-release-binaries.sh`, the only script the
    /// release and next workflows build with.
    Release,
    /// An optimised build nobody stamped and that sits outside `target/`:
    /// `cargo install --path`, an app-bundled CLI, a copied `--release`.
    Local,
    /// A development build ([`is_dev_build`]).
    Dev,
}

impl BuildKind {
    /// The token `PHUX_PROBE_BUILD_KIND=1 phux` prints; see [`Self::parse`].
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Release => "release",
            Self::Local => "local",
            Self::Dev => "dev",
        }
    }

    /// Parse a probe's output. `None` for a binary that predates the probe
    /// and answered with something else (its `--version` line).
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim() {
            "release" => Some(Self::Release),
            "local" => Some(Self::Local),
            "dev" => Some(Self::Dev),
            _ => None,
        }
    }
}

/// The environment variable that makes `phux` print its [`BuildKind`] and
/// exit, before parsing anything. A binary that predates it ignores the
/// variable and runs the accompanying `--version` instead.
pub const PROBE_BUILD_KIND_ENV: &str = "PHUX_PROBE_BUILD_KIND";

/// The environment variable that makes `phux` read an upgrade blob from
/// stdin and report whether it could resume from it, before parsing
/// anything. A binary that predates it runs the accompanying `--version`.
pub const PROBE_UPGRADE_BLOB_ENV: &str = "PHUX_PROBE_UPGRADE_BLOB";

/// Classify this executable.
#[must_use]
pub fn build_kind() -> BuildKind {
    if is_dev_build() {
        return BuildKind::Dev;
    }
    if option_env!("PHUX_RELEASE_ARTIFACT").is_some_and(|stamp| stamp == "1") {
        return BuildKind::Release;
    }
    BuildKind::Local
}

/// Whether this executable is a development build rather than a released one.
///
/// Two independent signals, either of which is sufficient:
///
/// * `debug_assertions` — an unoptimised `cargo build` / `cargo test` binary;
/// * the executable sits under a Cargo `target/` directory — which catches the
///   case `debug_assertions` misses, a local `cargo build --release` or
///   `cargo run --release` inside a checkout or an agent's worktree.
///
/// A released artifact (Homebrew, a distro package, `cargo install`ed into
/// `~/.cargo/bin`) matches neither and resolves to [`DEFAULT_PROFILE`].
#[must_use]
pub fn is_dev_build() -> bool {
    if cfg!(debug_assertions) {
        return true;
    }
    std::env::current_exe().is_ok_and(|exe| exe_is_under_cargo_target(&exe))
}

/// The path of the running binary, as the file that now sits there.
///
/// On Linux `current_exe` reads `/proc/self/exe`, which names a replaced or
/// unlinked image `<path> (deleted)`. After `phux update` (or a package
/// manager) swaps the binary in place, the installed file is `<path>` itself;
/// keeping the suffix wrote it into the service unit and made the server's
/// hot-swap open a file that does not exist.
pub fn running_executable() -> std::io::Result<PathBuf> {
    std::env::current_exe().map(|exe| without_deleted_suffix(&exe))
}

/// `path` without the ` (deleted)` suffix Linux gives an unlinked image.
#[must_use]
#[cfg(unix)]
pub fn without_deleted_suffix(path: &Path) -> PathBuf {
    use std::os::unix::ffi::OsStrExt as _;
    let bytes = path.as_os_str().as_bytes();
    let live = bytes.strip_suffix(b" (deleted)").unwrap_or(bytes);
    PathBuf::from(std::ffi::OsStr::from_bytes(live))
}

/// Windows executable paths have no Linux deleted-image suffix.
#[must_use]
#[cfg(not(unix))]
pub fn without_deleted_suffix(path: &Path) -> PathBuf {
    path.to_path_buf()
}

/// Whether `exe` lives under a Cargo `target/` directory.
///
/// Matches `…/target/release/phux` and `…/target/<triple>/release/phux`
/// alike by looking for a `target` component with at least one component
/// after it, rather than pinning a fixed depth.
fn exe_is_under_cargo_target(exe: &Path) -> bool {
    let mut components = exe.components();
    while let Some(component) = components.next() {
        if component.as_os_str() == "target" && components.clone().next().is_some() {
            return true;
        }
    }
    false
}

/// The per-user, per-profile runtime directory holding the socket and the
/// spawn lock.
///
/// `$XDG_RUNTIME_DIR/phux[-<profile>]` when `XDG_RUNTIME_DIR` is set,
/// otherwise `/run/user/<uid>/phux[-<profile>]` when that login runtime
/// directory exists and belongs to this user, otherwise
/// `/tmp/phux-<user>[-<profile>]`. The default profile is unsuffixed so
/// paths created by earlier releases stay valid.
///
/// The `/run/user/<uid>` step matters for sessions that do not set
/// `XDG_RUNTIME_DIR` (Tailscale SSH, cron): without it they look under
/// `/tmp` while the systemd `--user` server, which always has the variable,
/// listens under `/run/user/<uid>`.
#[must_use]
#[cfg(not(windows))]
pub fn runtime_dir() -> PathBuf {
    let (base, stem) = runtime_base();
    base.join(suffixed(&stem, &profile()))
}

/// The directory that holds [`runtime_dir`], and what that is called there for
/// the default profile.
#[cfg(not(windows))]
fn runtime_base() -> (PathBuf, String) {
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(login_runtime_dir);
    base.map_or_else(
        || (PathBuf::from("/tmp"), format!("phux-{}", user_segment())),
        |base| (base, "phux".to_owned()),
    )
}

/// The runtime directory of every profile that has one, this one's too.
#[must_use]
#[cfg(unix)]
pub fn runtime_dirs() -> Vec<PathBuf> {
    let (base, stem) = runtime_base();
    profile_dirs(&base, &stem, nix::unistd::getuid().as_raw())
}

/// The runtime directory of this profile: a native client has no server here.
#[must_use]
#[cfg(not(unix))]
pub fn runtime_dirs() -> Vec<PathBuf> {
    vec![runtime_dir()]
}

/// Those directories in `base` that are called `stem`, or `stem-PROFILE`, and
/// belong to `uid`.
#[cfg(unix)]
fn profile_dirs(base: &Path, stem: &str, uid: u32) -> Vec<PathBuf> {
    let found = std::fs::read_dir(base).into_iter().flatten().flatten();
    let mut dirs: Vec<_> = found
        .filter(|entry| {
            let name = entry.file_name();
            let rest = name.to_str().and_then(|name| name.strip_prefix(stem));
            rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
        })
        .map(|entry| entry.path())
        .filter(|dir| owned_dir(dir, uid))
        .collect();
    dirs.sort();
    dirs
}

/// Native Windows runtime state, separate from a WSL coordinator's socket.
#[must_use]
#[cfg(windows)]
pub fn runtime_dir() -> PathBuf {
    windows_data_dir()
        .join(suffixed("phux", &profile()))
        .join("run")
}

/// This machine's short host name: the node name up to its first dot, or
/// `local` when it has none. Project identities without a network remote
/// name it.
#[must_use]
pub fn local_host_name() -> String {
    let node = host_name();
    let short = node.split('.').next().unwrap_or_default();
    if short.is_empty() {
        "local".to_owned()
    } else {
        short.to_owned()
    }
}

#[cfg(unix)]
fn host_name() -> String {
    nix::unistd::gethostname()
        .ok()
        .map_or_default(|name| name.to_string_lossy().into_owned())
}

#[cfg(not(unix))]
fn host_name() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_default()
}

/// The per-user, per-profile state directory holding logs and provisioned
/// credentials.
///
/// `$XDG_STATE_HOME/phux[-<profile>]`, else `$HOME/.local/state/phux[-…]`.
/// A home shared with another machine that used it first puts this
/// machine's state in `machines/<identity>/` inside it ([`machine`]).
#[must_use]
#[cfg(not(windows))]
pub fn state_dir() -> PathBuf {
    let shared = shared_state_dir();
    #[cfg(unix)]
    let shared = machine::scope(shared);
    shared
}

/// [`state_dir`], for a caller that may write nothing at all: `state_dir`
/// marks a directory without an owner as this machine's.
#[must_use]
pub fn state_dir_as_found() -> PathBuf {
    #[cfg(unix)]
    return machine::scope_as_found(shared_state_dir());
    #[cfg(not(unix))]
    state_dir()
}

/// Why this machine's state is not in the shared state directory, when it
/// is not: the directory names another machine sharing this home.
#[must_use]
#[cfg(unix)]
pub fn foreign_state_note() -> Option<String> {
    machine::note(&shared_state_dir())
}

/// Always `None`: only Unix homes are shared between machines here.
#[must_use]
#[cfg(not(unix))]
pub const fn foreign_state_note() -> Option<String> {
    None
}

/// [`state_dir`] before it is scoped to a machine.
#[cfg(not(windows))]
fn shared_state_dir() -> PathBuf {
    let base = std::env::var_os("XDG_STATE_HOME")
        .filter(|v| !v.is_empty())
        .map_or_else(
            || {
                let mut home = std::env::var_os("HOME").map_or_else(PathBuf::new, PathBuf::from);
                home.push(".local");
                home.push("state");
                home
            },
            PathBuf::from,
        );
    base.join(suffixed("phux", &profile()))
}

/// Per-user native Windows state; never a path inside a WSL distribution.
#[must_use]
#[cfg(windows)]
pub fn state_dir() -> PathBuf {
    windows_data_dir().join(suffixed("phux", &profile()))
}

#[cfg(windows)]
pub(crate) fn windows_data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("USERPROFILE")
                .filter(|path| !path.is_empty())
                .map(|home| PathBuf::from(home).join("AppData").join("Local"))
        })
        .unwrap_or_else(std::env::temp_dir)
}

/// The canonical server log, `<state dir>/server.log`, used by every writer
/// and reader of "the server log".
#[must_use]
pub fn server_log_path() -> PathBuf {
    state_dir().join("server.log")
}

/// Directory of local bug-report bundles: `$XDG_STATE_HOME/<profile-dir>/reports`.
///
/// Written by the TUI `report-bug` action and `phux report new`; listed by
/// `phux report`. Each subdirectory is one report; `latest` is a pointer at
/// the newest.
#[must_use]
pub fn reports_dir() -> PathBuf {
    state_dir().join("reports")
}

/// Append `-<profile>` unless the profile is the default one.
fn suffixed(stem: &str, profile: &str) -> String {
    if profile == DEFAULT_PROFILE {
        stem.to_owned()
    } else {
        format!("{stem}-{profile}")
    }
}

/// This user's `/run/user/<uid>`, if the login manager created it.
#[cfg(unix)]
fn login_runtime_dir() -> Option<PathBuf> {
    let uid = nix::unistd::getuid().as_raw();
    let dir = PathBuf::from(format!("/run/user/{uid}"));
    owned_dir(&dir, uid).then_some(dir)
}

#[cfg(all(not(unix), not(windows)))]
const fn login_runtime_dir() -> Option<PathBuf> {
    None
}

#[cfg(unix)]
fn owned_dir(dir: &Path, uid: u32) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    std::fs::metadata(dir).is_ok_and(|meta| meta.is_dir() && meta.uid() == uid)
}

/// The path segment identifying the user, for the `/tmp` fallback.
///
/// Only needs to be unique per user on a shared machine; the directory is
/// created `0700` and its ownership is verified before use.
#[cfg(not(windows))]
pub(crate) fn user_segment() -> String {
    std::env::var("UID")
        .ok()
        .or_else(|| std::env::var("USER").ok())
        .unwrap_or_else(|| DEFAULT_PROFILE.to_owned())
}

#[cfg(unix)]
pub mod machine;
mod ssh_control;
pub use ssh_control::ssh_control_dir;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(unix)]
    fn a_replaced_binary_resolves_to_its_installed_path() {
        assert_eq!(
            without_deleted_suffix(Path::new("/home/u/.local/bin/phux (deleted)")),
            PathBuf::from("/home/u/.local/bin/phux")
        );
        assert_eq!(
            without_deleted_suffix(Path::new("/opt/homebrew/bin/phux")),
            PathBuf::from("/opt/homebrew/bin/phux")
        );
    }

    #[test]
    #[cfg(not(unix))]
    fn non_unix_executable_paths_are_preserved() {
        let path = Path::new(r"C:\Users\me\phux (deleted)");
        assert_eq!(without_deleted_suffix(path), path);
    }

    #[test]
    #[cfg(windows)]
    fn native_windows_state_and_config_use_native_application_data() {
        let base = windows_data_dir();
        assert!(runtime_dir().starts_with(&base));
        assert!(state_dir().starts_with(&base));
        assert_eq!(
            crate::loader::config_path(),
            base.join("phux").join("config.toml")
        );
        assert_eq!(
            crate::socket::default_socket_path(),
            runtime_dir().join("phux.sock")
        );
    }

    #[test]
    #[cfg(unix)]
    fn login_runtime_dir_must_exist_and_be_ours() {
        let dir = tempfile::tempdir().expect("tempdir");
        let uid = nix::unistd::getuid().as_raw();
        assert!(owned_dir(dir.path(), uid));
        assert!(!owned_dir(dir.path(), uid.wrapping_add(1)));
        assert!(!owned_dir(&dir.path().join("missing"), uid));
    }

    #[test]
    fn every_profile_has_a_directory_and_nobody_elses_is_taken() {
        let dir = tempfile::tempdir().expect("tempdir");
        for name in ["phux", "phux-work", "phuxury", "other"] {
            std::fs::create_dir(dir.path().join(name)).expect("directory");
        }
        std::fs::write(dir.path().join("phux-file"), "").expect("file");
        let uid = nix::unistd::getuid().as_raw();
        let found = profile_dirs(dir.path(), "phux", uid);
        assert_eq!(
            found,
            ["phux", "phux-work"].map(|name| dir.path().join(name))
        );
        assert!(profile_dirs(dir.path(), "phux", uid.wrapping_add(1)).is_empty());
    }

    #[test]
    fn only_non_default_profile_paths_carry_the_suffix() {
        for (base, profile, path) in [
            ("phux", DEFAULT_PROFILE, "phux"),
            ("phux-phall", DEFAULT_PROFILE, "phux-phall"),
            ("phux", DEV_PROFILE, "phux-dev"),
            ("phux-phall", "wt7", "phux-phall-wt7"),
        ] {
            assert_eq!(suffixed(base, profile), path);
        }
    }

    #[test]
    fn profile_names_cannot_escape_the_runtime_root() {
        assert_eq!(sanitize_profile("../../etc"), "etc");
        assert_eq!(sanitize_profile("a/b"), "a-b");
        assert_eq!(sanitize_profile("ok-name_1.2"), "ok-name_1.2");
    }

    #[test]
    fn an_unusable_profile_name_falls_back_to_dev_not_production() {
        // A caller who asked for a named instance must never be aliased onto
        // the day-to-day socket by a sanitising accident.
        assert_eq!(sanitize_profile("///"), DEV_PROFILE);
        assert_eq!(sanitize_profile("..."), DEV_PROFILE);
    }

    #[test]
    fn build_kind_probe_round_trips_and_ignores_old_binaries() {
        for kind in [BuildKind::Release, BuildKind::Local, BuildKind::Dev] {
            assert_eq!(
                BuildKind::parse(&format!("{}\n", kind.as_str())),
                Some(kind)
            );
        }
        // A binary from before the probe prints its `--version` line.
        assert_eq!(BuildKind::parse("phux 0.45.0\n"), None);
    }

    #[test]
    fn test_binaries_are_dev_builds() {
        assert_eq!(build_kind(), BuildKind::Dev);
    }

    #[test]
    fn only_cargo_target_layouts_are_dev() {
        for (exe, dev) in [
            ("/home/u/src/phux/target/release/phux", true),
            (
                "/home/u/src/phux/target/aarch64-apple-darwin/release/phux",
                true,
            ),
            ("/w/.claude/worktrees/x/target/debug/phux", true),
            ("/opt/homebrew/bin/phux", false),
            ("/usr/local/bin/phux", false),
            ("/home/u/.cargo/bin/phux", false),
            // A trailing `target` with nothing after it is a binary *named*
            // target, not a build directory.
            ("/usr/local/bin/target", false),
        ] {
            assert_eq!(exe_is_under_cargo_target(Path::new(exe)), dev, "{exe}");
        }
    }
}
