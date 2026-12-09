//! Is the state directory this machine's alone? A home shared between
//! machines puts its SQLite stores on a network filesystem, where WAL mode
//! is unsupported.

use std::path::Path;

use super::Check;

/// The `state` check: a warning when another machine owns the shared state
/// directory, or when it is on a network filesystem.
pub(super) fn check_state() -> Check {
    let state = phux_config::instance::state_dir();
    if let Some(note) = phux_config::instance::foreign_state_note() {
        return Check::warn(
            "state",
            note,
            "each machine sharing this home keeps its own sessions; nothing was moved",
        );
    }
    if let Some(fs) = network_filesystem(&state) {
        return Check::warn(
            "state",
            format!("{} is on a network filesystem ({fs})", state.display()),
            "SQLite stores there are safe only while one machine uses them; \
             point XDG_STATE_HOME at a local disk",
        );
    }
    Check::pass("state", state.display().to_string())
}

/// The network filesystem `dir`, or its nearest existing ancestor, is on.
#[cfg(target_os = "linux")]
fn network_filesystem(dir: &Path) -> Option<String> {
    let stat = dir
        .ancestors()
        .find_map(|dir| rustix::fs::statfs(dir).ok())?;
    // statfs(2) magic numbers.
    #[allow(
        clippy::useless_conversion,
        reason = "`f_type` is 64-bit here but 32-bit on other Linux targets"
    )]
    let name = match i64::from(stat.f_type) & 0xFFFF_FFFF {
        0x6969 => "nfs",
        0x517B | 0xFE53_4D42 | 0xFF53_4D42 => "smb",
        0x00C3_6400 => "ceph",
        0x0BD0_0BD0 => "lustre",
        0x4750_4653 => "gpfs",
        0x5346_414F => "afs",
        _ => return None,
    };
    Some(name.to_owned())
}

/// The network filesystem `dir`, or its nearest existing ancestor, is on.
#[cfg(target_os = "macos")]
fn network_filesystem(dir: &Path) -> Option<String> {
    let stat = dir
        .ancestors()
        .find_map(|dir| rustix::fs::statfs(dir).ok())?;
    let name: String = stat
        .f_fstypename
        .iter()
        .map(|c| char::from(c.to_ne_bytes()[0]))
        .take_while(|c| *c != '\0')
        .collect();
    matches!(name.as_str(), "nfs" | "smbfs" | "afpfs" | "webdav").then_some(name)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
const fn network_filesystem(_dir: &Path) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_local_directory_is_not_a_network_filesystem() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert_eq!(super::network_filesystem(&dir.path().join("missing")), None);
    }
}
