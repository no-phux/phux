//! A `rex` command for the plugins that run one.
//!
//! Rex plugins run the Rex command-line tool from their helper scripts:
//! `rex focus`, `rex send -b`, `rex block capture`, `rex do`. They find it
//! at `$REX_BIN_DIR/rex`. [`install`] writes a `rex` that runs those on
//! phux (`rex.sh`), and phux hands its directory to Lua, to the commands
//! Lua starts, and to the panes it floats, as `REX_BIN_DIR`.

use std::path::{Path, PathBuf};
#[cfg(feature = "phux")]
use std::sync::OnceLock;

/// The environment variable plugins find the `rex` command through.
pub const REX_BIN_DIR: &str = "REX_BIN_DIR";

const SCRIPT: &str = include_str!("rex.sh");

/// The line in [`SCRIPT`] that [`script`] sets to this phux (shell, not a
/// format string).
#[allow(clippy::literal_string_with_formatting_args)]
const BINARY_LINE: &str = "PHUX=${PHUX:-phux}";

/// The directory holding phux's `rex`, written on first use. `None` when
/// it can't be written; plugins then find whatever `rex` is installed.
#[cfg(feature = "phux")]
#[must_use]
pub fn install() -> Option<PathBuf> {
    static DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    DIR.get_or_init(|| install_in(&phux_config::instance::state_dir()))
        .clone()
}

/// Writes phux's `rex` to `rex-bin/` in `state_dir`, running the program
/// that called this, and returns that directory. `None` when it can't be
/// written. For hosts that keep their own state folder.
#[must_use]
pub fn install_in(state_dir: &Path) -> Option<PathBuf> {
    let phux = std::env::current_exe().ok()?;
    let dir = state_dir.join("rex-bin");
    match write(&dir, &phux) {
        Ok(()) => Some(dir),
        Err(error) => {
            tracing::warn!(dir = %dir.display(), %error, "lua: can't write the rex command");
            None
        }
    }
}

/// Writes `dir/rex` running `phux`, unless it already does.
fn write(dir: &Path, phux: &Path) -> std::io::Result<()> {
    let text = script(phux);
    let path = dir.join("rex");
    if std::fs::read_to_string(&path).is_ok_and(|old| old == text) {
        return Ok(());
    }
    std::fs::create_dir_all(dir)?;
    // Write beside it and rename, so a plugin never runs half a file.
    let partial = dir.join(format!(".rex.{}", std::process::id()));
    std::fs::write(&partial, text)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&partial, std::fs::Permissions::from_mode(0o755))?;
    }
    std::fs::rename(&partial, &path)
}

/// The script, set to run `phux`.
fn script(phux: &Path) -> String {
    let quoted = phux.to_string_lossy().replace('\'', r"'\''");
    SCRIPT.replacen(BINARY_LINE, &format!("PHUX='{quoted}'"), 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_script_runs_this_phux_and_is_rewritten_only_on_change() {
        let dir = tempfile::tempdir().expect("tempdir");
        let phux = Path::new("/opt/it's/phux");
        write(dir.path(), phux).expect("write");
        let text = std::fs::read_to_string(dir.path().join("rex")).expect("read");
        assert!(text.contains(r"PHUX='/opt/it'\''s/phux'"), "{text}");
        assert!(!text.contains("PHUX:-phux"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(dir.path().join("rex"))
                .expect("meta")
                .permissions()
                .mode();
            assert_eq!(mode & 0o111, 0o111);
        }
        write(dir.path(), phux).expect("rewrite");
        assert_eq!(std::fs::read_dir(dir.path()).expect("list").count(), 1);
    }
}
