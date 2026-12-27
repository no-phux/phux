//! The terminal engine the app links: phux's, written in Blood
//! (blood/engine/README.md). The Rust bindings take it from `GHOSTTY_DIR`; without
//! one they build libghostty instead, so a build here names it or stops.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};

/// Where the bindings look for an engine.
pub(crate) const PREFIX: &str = "GHOSTTY_DIR";
/// What the bindings read before `PREFIX`, each a way back to libghostty.
pub(crate) const OVERRIDES: [&str; 3] = [
    "GHOSTTY_SOURCE_DIR",
    "GHOSTTY_LIB_DIR",
    "GHOSTTY_INCLUDE_DIR",
];

/// What a Blood program prints when it stops itself. libghostty has nothing
/// like it.
const MARK: &[u8] = b"blood failure at: ";

type Var<'a> = &'a dyn Fn(&str) -> Option<OsString>;

/// Builds the engine for `target`, one of Blood's names, and prints its
/// prefix. An engine already built is reused. Run it from the
/// repository root.
pub(crate) fn command(target: &str, var: Var<'_>) -> Result<Vec<String>> {
    let set = |name: &str| var(name).filter(|value| !value.is_empty());
    let cache = set("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| set("HOME").map(|home| PathBuf::from(home).join(".cache")))
        .context("neither XDG_CACHE_HOME nor HOME is set")?;
    let directory = cache.join("phux/blood").display().to_string();
    let head = ["bun", "tools/main.ts", "blood-engine", &directory];
    Ok(head
        .into_iter()
        .chain([target])
        .map(str::to_owned)
        .collect())
}

/// The one line `command` printed.
pub(crate) fn prefix(stdout: &str) -> Result<String> {
    let prefix = stdout.trim();
    if prefix.is_empty() || prefix.contains('\n') {
        bail!("blood-engine named no engine: {stdout:?}");
    }
    Ok(prefix.to_owned())
}

/// Fail unless the archive under `prefix` is the Blood engine: `GHOSTTY_DIR`
/// may name another. The archive is asked, not the app, because a release
/// link drops what the app never calls.
pub(crate) fn check(prefix: &str) -> Result<()> {
    let archive = Path::new(prefix).join("lib/libghostty-vt.a");
    let bytes = std::fs::read(&archive).with_context(|| archive.display().to_string())?;
    let found = bytes
        .iter()
        .enumerate()
        .any(|(at, byte)| *byte == MARK[0] && bytes[at..].starts_with(MARK));
    if !found {
        bail!("{} is not phux's Blood engine", archive.display());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(set: &'static [(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        move |name| {
            let found = set.iter().find(|(key, _)| *key == name);
            found.map(|(_, value)| value.into())
        }
    }

    #[test]
    fn an_engine_that_was_not_named_stops_the_build() {
        assert_eq!(prefix("/engine\n").unwrap(), "/engine");
        for silent in ["", "\n", "/engine\nnoise\n"] {
            assert!(prefix(silent).is_err());
        }
    }

    #[test]
    fn another_engine_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let prefix = dir.path().display().to_string();
        assert!(check(&prefix).is_err());
        let archive = dir.path().join("lib/libghostty-vt.a");
        std::fs::create_dir(dir.path().join("lib")).unwrap();
        std::fs::write(&archive, "bb blood failure at: %s").unwrap();
        check(&prefix).unwrap();
        std::fs::write(&archive, "ghostty blood failure").unwrap();
        assert!(check(&prefix).is_err());
    }

    #[test]
    fn a_target_is_named_and_the_cache_can_move() {
        let cache = vars(&[("HOME", "/h"), ("XDG_CACHE_HOME", "/c")]);
        let command = command("ios-arm64", &cache).unwrap();
        assert_eq!(command[3..], ["/c/phux/blood", "ios-arm64"]);
        let home = vars(&[("HOME", "/h"), ("XDG_CACHE_HOME", "")]);
        let command = super::command("ios-arm64", &home).unwrap();
        assert_eq!(command[3], "/h/.cache/phux/blood");
        assert!(super::command("ios-arm64", &vars(&[])).is_err());
    }
}
