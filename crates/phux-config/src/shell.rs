//! Which shell `defaults.shell` resolves to.

use std::path::Path;

/// The shell for server-spawned panes: `configured` (`defaults.shell`) when
/// non-blank, else the passwd login shell when usable, else `$SHELL`, else
/// `/bin/sh`.
#[must_use]
pub fn resolve_shell(configured: Option<&str>) -> String {
    resolve_shell_from(
        configured,
        passwd_login_shell().filter(|shell| is_usable_login_shell(shell)),
        std::env::var("SHELL").ok(),
    )
}

/// The current user's login shell from the passwd database.
///
/// Usability is checked by the caller so this stays a plain lookup.
#[cfg(unix)]
fn passwd_login_shell() -> Option<String> {
    nix::unistd::User::from_uid(nix::unistd::Uid::current())
        .ok()
        .flatten()
        .and_then(|user| user.shell.into_os_string().into_string().ok())
}

#[cfg(not(unix))]
fn passwd_login_shell() -> Option<String> {
    None
}

/// Env-independent core of [`resolve_shell`].
///
/// `passwd_shell` is already filtered to a usable login shell. This function
/// does not touch the filesystem, so precedence tests do not depend on which
/// shells the host has installed.
fn resolve_shell_from(
    configured: Option<&str>,
    passwd_shell: Option<String>,
    env_shell: Option<String>,
) -> String {
    configured
        .map(str::trim)
        .filter(|shell| !shell.is_empty())
        .map(str::to_owned)
        .or_else(|| passwd_shell.filter(|shell| !shell.is_empty()))
        .or_else(|| env_shell.filter(|shell| !shell.is_empty()))
        .unwrap_or_else(|| "/bin/sh".to_owned())
}

/// Whether a passwd login shell is an absolute executable, excluding the
/// non-interactive placeholders `nologin` and `false`.
fn is_usable_login_shell(shell: &str) -> bool {
    let path = Path::new(shell);
    if !path.is_absolute() {
        return false;
    }
    let placeholder = path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| matches!(name, "nologin" | "false"));
    !placeholder && crate::is_executable(path)
}

#[cfg(test)]
mod tests {
    use super::{is_usable_login_shell, resolve_shell_from};

    #[test]
    fn resolve_shell_precedence() {
        let passwd_zsh = || Some("/bin/zsh".to_owned());
        let bash = || Some("/bin/bash".to_owned());

        assert_eq!(
            resolve_shell_from(Some("/opt/fancy/fish"), passwd_zsh(), bash()),
            "/opt/fancy/fish"
        );
        assert_eq!(
            resolve_shell_from(Some("  "), passwd_zsh(), bash()),
            "/bin/zsh"
        );
        assert_eq!(resolve_shell_from(None, passwd_zsh(), bash()), "/bin/zsh");
        assert_eq!(
            resolve_shell_from(None, Some(String::new()), bash()),
            "/bin/bash"
        );
        assert_eq!(
            resolve_shell_from(None, None, Some(String::new())),
            "/bin/sh"
        );
        assert_eq!(resolve_shell_from(None, None, None), "/bin/sh");
    }

    #[test]
    fn unusable_login_shells_are_skipped() {
        assert!(!is_usable_login_shell(""));
        assert!(!is_usable_login_shell("zsh"));
        assert!(!is_usable_login_shell("/usr/sbin/nologin"));
        assert!(!is_usable_login_shell("/bin/false"));
        assert!(!is_usable_login_shell("/nonexistent/shell"));

        let dir = tempfile::tempdir().expect("tempdir");
        let placeholder = dir.path().join("false");
        std::fs::write(&placeholder, b"#!/bin/sh\n").expect("write");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&placeholder, std::fs::Permissions::from_mode(0o755))
                .expect("mode");
        }
        let placeholder = placeholder.to_str().expect("utf-8");
        assert!(!is_usable_login_shell(placeholder));

        let bin = dir.path().join("zsh");
        std::fs::write(&bin, b"#!/bin/sh\n").expect("write");
        let bin_str = bin.to_str().expect("utf-8");
        assert!(!is_usable_login_shell(bin_str));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).expect("mode");
            assert!(is_usable_login_shell(bin_str));
        }
    }
}
