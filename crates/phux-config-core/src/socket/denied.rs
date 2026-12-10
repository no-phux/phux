//! Why this user may not open a server socket, and what to do about it.

use std::path::Path;

/// The remedy for a permission-denied connect to `socket`.
///
/// Who owns it and who to run phux as, or the `chmod` that reopens the user's
/// own socket. `None` when neither the socket nor its directories explain the refusal.
#[must_use]
#[cfg(unix)]
pub fn denied_remedy(socket: &Path) -> Option<String> {
    use std::os::unix::fs::MetadataExt as _;

    let me = nix::unistd::geteuid().as_raw();
    // A directory this user can't search hides the socket: blame the nearest
    // ancestor that can still be read. A missing socket blames nothing.
    let (path, meta) = socket
        .ancestors()
        .find_map(|path| match std::fs::metadata(path) {
            Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => None,
            read => Some(read.map(|meta| (path, meta))),
        })?
        .ok()?;
    let (what, needed) = if path == socket {
        ("socket", 0o600)
    } else {
        ("directory", 0o700)
    };
    if meta.uid() != me {
        let owner = user_name(meta.uid());
        return Some(format!(
            "the {what} {} belongs to {owner}: run phux as {owner}",
            path.display()
        ));
    }
    let mode = meta.mode() & 0o777;
    (mode & needed != needed).then(|| {
        format!(
            "the {what}'s mode is {mode:04o}, which locks you out: run `chmod {needed:o} {}`",
            path.display()
        )
    })
}

/// Unix permissions are the only refusal this explains.
#[must_use]
#[cfg(not(unix))]
pub const fn denied_remedy(_socket: &Path) -> Option<String> {
    None
}

#[cfg(unix)]
fn user_name(uid: u32) -> String {
    nix::unistd::User::from_uid(uid.into())
        .ok()
        .flatten()
        .map_or_else(|| format!("uid {uid}"), |user| user.name)
}

#[cfg(all(test, unix))]
#[allow(clippy::expect_used, reason = "test")]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::Path;

    use super::denied_remedy;

    fn chmod(path: &Path, mode: u32) {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).expect("chmod");
    }

    #[test]
    fn the_users_own_socket_gets_the_chmod_that_reopens_it() {
        if nix::unistd::geteuid().is_root() {
            return;
        }
        let dir = tempfile::tempdir().expect("tempdir");
        let locked = dir.path().join("locked");
        std::fs::create_dir(&locked).expect("dir");
        let socket = locked.join("phux.sock");
        std::fs::write(&socket, "").expect("file");
        chmod(&socket, 0o600);
        assert_eq!(denied_remedy(&socket), None);

        chmod(&socket, 0o000);
        let remedy = denied_remedy(&socket).expect("remedy");
        assert!(remedy.contains("mode is 0000"), "{remedy}");
        assert!(
            remedy.contains(&format!("chmod 600 {}", socket.display())),
            "{remedy}"
        );

        chmod(&locked, 0o000);
        let remedy = denied_remedy(&socket).expect("remedy");
        chmod(&locked, 0o700);
        assert!(
            remedy.contains(&format!("chmod 700 {}`", locked.display())),
            "{remedy}"
        );
    }

    #[test]
    fn another_users_path_names_them() {
        if nix::unistd::geteuid().is_root() {
            return;
        }
        assert_eq!(denied_remedy(Path::new("/phux-no-such.sock")), None);
        // Root's home: closed to everyone else on both platforms.
        let home = Path::new(if cfg!(target_os = "macos") {
            "/private/var/root"
        } else {
            "/root"
        });
        let closed = std::fs::read_dir(home)
            .is_err_and(|err| err.kind() == std::io::ErrorKind::PermissionDenied);
        if closed {
            assert_eq!(
                denied_remedy(&home.join("phux.sock")),
                Some(format!(
                    "the directory {} belongs to root: run phux as root",
                    home.display()
                ))
            );
        }
    }
}
