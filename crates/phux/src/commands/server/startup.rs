//! What the server does once around its start, beside serving.

use std::ffi::OsString;
use std::path::Path;

/// `[restore] on-start`: run `phux restore` against this server as its own
/// process, so a slow relaunch never holds up the listener. After an upgrade
/// handoff nothing ended, and it finds nothing to do.
pub(super) fn restore_in_background(socket: &Path) {
    let spawned = std::env::current_exe().and_then(|exe| {
        std::process::Command::new(exe)
            .arg("--socket")
            .arg(socket)
            .arg("restore")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
    });
    match spawned {
        // Reaped on a thread, so it leaves no zombie.
        Ok(mut child) => drop(std::thread::spawn(move || child.wait())),
        Err(err) => warn!("restore on start: could not run phux restore: {err}"),
    }
}

/// `[defaults] shell-integration`: write the files that make zsh and fish
/// mark their prompts, and have every default shell started from here load
/// them (bash needs no file). A failure leaves panes as they were.
pub(super) fn shell_integration(enabled: bool) {
    if !enabled {
        return;
    }
    let dir = phux_config::instance::state_dir().join("shell-integration");
    match crate::commands::shell_integration::write_files(&dir) {
        Ok(()) => phux_terminal_api::launch::enable_shell_integration(dir),
        Err(err) => warn!(
            "shell integration: could not write {}: {err}",
            dir.display()
        ),
    }
}

/// Make the state directory owner-only before anything writes into it: every
/// other writer takes it as it finds it. Best effort; what needs it private
/// checks for itself.
pub(super) fn private_state_dir() {
    let dir = phux_config::instance::state_dir();
    let made =
        phux_server::owner_dir::create(&dir).and_then(|()| phux_server::owner_dir::tighten(&dir));
    if let Err(err) = made {
        tracing::debug!("could not make {} owner-only: {err}", dir.display());
    }
}

/// The stand-in browser: ask the person typing in the pane to open the link
/// on their machine, with the `phux` this server runs (`exe`). When nothing
/// opened it, put it on their clipboard (OSC 52, the path copy uses) and in
/// the pane.
fn browser_stand_in(exe: &str) -> String {
    format!(
        "#!/bin/sh
{} open-url -- \"$1\" </dev/null >/dev/null 2>&1 && exit 0
printf '\\033]52;c;%s\\a' \"$(printf %s \"$1\" | base64 | tr -d '\\n')\" > /dev/tty
printf 'Open this on your own machine (copied to your clipboard):\\n%s\\n' \"$1\" > /dev/tty
",
        shell_words::quote(exe)
    )
}

/// What unset `[defaults] browser-shim` means: on when nothing a pane
/// opens here reaches a screen (not macOS, and the server, whose environment
/// panes inherit, has neither `DISPLAY` nor `WAYLAND_DISPLAY`) and no
/// `BROWSER` was given to the server.
pub(super) fn no_screen(var: impl Fn(&str) -> Option<OsString>) -> bool {
    let set = |key| var(key).is_some_and(|value| !value.is_empty());
    !cfg!(target_os = "macos") && !set("DISPLAY") && !set("WAYLAND_DISPLAY") && !set("BROWSER")
}

/// `[defaults] browser-shim`: write the stand-in, point every pane's
/// `BROWSER` at it, and put it last on their `PATH` as `xdg-open`, for a host
/// without one. A failure leaves panes as they were.
pub(super) fn browser_shim(enabled: bool) {
    if !enabled {
        return;
    }
    let dir = phux_config::instance::state_dir();
    match write_stand_ins(&dir) {
        Ok(env) => phux_terminal_api::launch::set_pane_env(env),
        Err(err) => warn!("browser shim: could not write to {}: {err}", dir.display()),
    }
}

/// Variables panes start with beyond the server's own environment. Install
/// after the browser shim, so a `PATH` set in `[defaults.env]` wins.
pub(super) fn pane_env(configured: &std::collections::BTreeMap<String, String>) {
    let system = if cfg!(target_os = "linux") {
        std::fs::read_to_string("/etc/environment").unwrap_or_default()
    } else {
        String::new()
    };
    #[cfg(target_os = "macos")]
    let temp_dir = phux_server::daemon::user_temp_dir;
    #[cfg(not(target_os = "macos"))]
    let temp_dir = || None;
    let env = pane_vars(configured, &system, temp_dir, |key| {
        std::env::var_os(key).is_some()
    });
    phux_terminal_api::launch::set_pane_env(env);
}

/// Weakest first, so a later one wins: what `system` (`/etc/environment`)
/// sets and the server's environment lacks, as an ssh login gets it from
/// PAM; the per-user `TMPDIR` when the server has none; then `configured`.
/// The server's environment beats the first two, `configured` beats it, and a
/// per-spawn env beats all of them. Nothing here is logged.
fn pane_vars(
    configured: &std::collections::BTreeMap<String, String>,
    system: &str,
    temp_dir: impl FnOnce() -> Option<OsString>,
    server_has: impl Fn(&str) -> bool,
) -> Vec<(OsString, OsString)> {
    let mut env: Vec<(OsString, OsString)> = etc_environment(system)
        .filter(|(key, _)| !server_has(key))
        .map(|(key, value)| (key.into(), value.into()))
        .collect();
    if !server_has("TMPDIR")
        && let Some(dir) = temp_dir()
    {
        env.push(("TMPDIR".into(), dir));
    }
    env.extend(configured.iter().map(|(k, v)| (k.into(), v.into())));
    env
}

/// The `KEY=VALUE` lines of an `/etc/environment`, as `pam_env` reads it: `#`
/// comments, an optional `export `, and one pair of matching quotes around a
/// value removed. Nothing is expanded.
fn etc_environment(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.lines().filter_map(|line| {
        let line = line.trim();
        let line = line.strip_prefix("export ").unwrap_or(line);
        let (key, value) = line.split_once('=')?;
        let named = !key.is_empty()
            && !key.starts_with(|c: char| c.is_ascii_digit())
            && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        let unquoted = ['"', '\'']
            .into_iter()
            .find_map(|quote| value.strip_prefix(quote)?.strip_suffix(quote));
        named.then_some((key, unquoted.unwrap_or(value)))
    })
}

/// Write both stand-ins under `dir`; the variables that point panes at them.
fn write_stand_ins(dir: &Path) -> std::io::Result<Vec<(OsString, OsString)>> {
    use std::os::unix::fs::PermissionsExt as _;
    let exe = std::env::current_exe()?;
    let script = browser_stand_in(&exe.to_string_lossy());
    let bin = dir.join("browser-shim");
    let browser = dir.join("phux-browser");
    phux_server::owner_dir::create(dir)?;
    phux_server::owner_dir::create(&bin)?;
    for path in [&browser, &bin.join("xdg-open")] {
        std::fs::write(path, &script)?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))?;
    }
    let mut env = vec![("BROWSER".into(), browser.into())];
    if let Some(path) = std::env::var_os("PATH") {
        let dirs = std::env::split_paths(&path).filter(|dir| *dir != bin);
        if let Ok(path) = std::env::join_paths(dirs.chain([bin.clone()])) {
            env.push(("PATH".into(), path));
        }
    }
    Ok(env)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(env: &[(OsString, OsString)]) -> Vec<(&str, &str)> {
        fn text(s: &OsString) -> &str {
            s.to_str().unwrap_or("non-utf-8")
        }
        env.iter().map(|(k, v)| (text(k), text(v))).collect()
    }

    /// Unset `browser-shim` is on where a pane's browser reaches no screen.
    #[test]
    fn no_screen_is_a_server_without_a_display() {
        let env = |pairs: &'static [(&str, &str)]| {
            move |key: &str| {
                pairs
                    .iter()
                    .find(|(k, _)| *k == key)
                    .map(|(_, v)| OsString::from(v))
            }
        };
        let headless = no_screen(env(&[("DISPLAY", "")]));
        assert_eq!(headless, cfg!(not(target_os = "macos")));
        assert!(!no_screen(env(&[("DISPLAY", ":0")])));
        assert!(!no_screen(env(&[("WAYLAND_DISPLAY", "wayland-1")])));
        assert!(!no_screen(env(&[("BROWSER", "w3m")])));
    }

    #[test]
    fn etc_environment_is_read_as_pam_env_reads_it() {
        let text = "\
# a comment
PATH=\"/usr/local/bin:/usr/bin\"
export EDITOR=vi
  LANG='C.UTF-8'
HALF=\"open
EMPTY=
RAW=$HOME/x
not a pair
1BAD=x
BAD-NAME=x
";
        assert_eq!(
            etc_environment(text).collect::<Vec<_>>(),
            [
                ("PATH", "/usr/local/bin:/usr/bin"),
                ("EDITOR", "vi"),
                ("LANG", "C.UTF-8"),
                ("HALF", "\"open"),
                ("EMPTY", ""),
                ("RAW", "$HOME/x"),
            ]
        );
    }

    /// Config beats the server's environment, which beats `/etc/environment`
    /// and the stand-in `TMPDIR`; a per-spawn env beats them all.
    #[test]
    fn pane_variables_layer_in_precedence_order() {
        let configured = [("PANE_TEST_SHARED", "config"), ("GH_HOST", "config")]
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .into();
        let system = "PANE_TEST_SHARED=system\nLANG=system\nHOME=system\n";
        let temp_dir = || Some("/tmp/T".into());
        let env = pane_vars(&configured, system, temp_dir, |key| key == "HOME");
        assert_eq!(
            vars(&env),
            [
                ("PANE_TEST_SHARED", "system"),
                ("LANG", "system"),
                ("TMPDIR", "/tmp/T"),
                ("GH_HOST", "config"),
                ("PANE_TEST_SHARED", "config"),
            ],
            "HOME stays the server's, and a later entry wins"
        );
        let with_tmpdir = pane_vars(&configured, "", temp_dir, |key| key == "TMPDIR");
        assert!(with_tmpdir.iter().all(|(k, _)| k != "TMPDIR"));

        // Only the test's own name reaches this process's panes.
        let shared = env.into_iter().filter(|(k, _)| k == "PANE_TEST_SHARED");
        phux_terminal_api::launch::set_pane_env(shared.collect());
        let mut spawned = phux_terminal_api::launch::LaunchCommand::new("sh");
        assert_eq!(spawned.get_env("PANE_TEST_SHARED"), Some("config".as_ref()));
        spawned.env("PANE_TEST_SHARED", "per-spawn");
        assert_eq!(
            spawned.get_env("PANE_TEST_SHARED"),
            Some("per-spawn".as_ref())
        );
    }
}
