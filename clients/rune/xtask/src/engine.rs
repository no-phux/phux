//! The terminal engine the app links: phux's, written in Blood
//! (blood/ghostty/README.md). The Rust bindings take it from `GHOSTTY_DIR`; without
//! one they build libghostty instead, so a build here names it or stops.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};

use crate::process::{Cmd, Runner};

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

/// Builds the engine for `target`, one of Blood's names, or for this host,
/// and prints its prefix. An engine already built is reused. Run it from the
/// repository root.
pub(crate) fn command(target: Option<&str>, var: Var<'_>) -> Result<Vec<String>> {
    let set = |name: &str| var(name).filter(|value| !value.is_empty());
    let cache = set("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| set("HOME").map(|home| PathBuf::from(home).join(".cache")))
        .context("neither XDG_CACHE_HOME nor HOME is set")?;
    let directory = cache.join("phux/blood").display().to_string();
    let head = ["bun", "tools/main.ts", "blood-engine", &directory];
    Ok(head.into_iter().chain(target).map(str::to_owned).collect())
}

/// The one line `command` printed.
pub(crate) fn prefix(stdout: &str) -> Result<String> {
    let prefix = stdout.trim();
    if prefix.is_empty() || prefix.contains('\n') {
        bail!("blood-engine named no engine: {stdout:?}");
    }
    Ok(prefix.to_owned())
}

/// This host's engine: the one `GHOSTTY_DIR` names, already built, or a new
/// one.
pub(crate) fn host(runner: &mut impl Runner, var: Var<'_>) -> Result<String> {
    if let Some(name) = OVERRIDES.into_iter().find(|name| var(name).is_some()) {
        bail!("{name} is set, and would link libghostty; unset it");
    }
    if let Some(built) = var(PREFIX).filter(|value| !value.is_empty()) {
        return Ok(built.to_string_lossy().into_owned());
    }
    eprintln!("building phux's Blood engine; the first time takes minutes");
    let build = Cmd::new(&command(None, var)?)
        .cwd(crate::paths::repo())
        .check()
        .capture();
    prefix(&runner.must(&build)?.stdout)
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

/// Fail if `binary` has the engine and `notices` lacks Blood's notice.
pub(crate) fn noticed(runner: &mut impl Runner, notices: &Path, binary: &Path) -> Result<()> {
    let script = crate::paths::repo().join("packaging/check-engine-notice.sh");
    let paths = [&script, notices, binary].map(|path| path.display().to_string());
    let argv: Vec<&str> = std::iter::once("bash")
        .chain(paths.iter().map(String::as_str))
        .collect();
    runner.must(&Cmd::new(&argv).check())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::{Output, RunError};

    struct Fake(Vec<Cmd>, Option<&'static str>);

    impl Runner for Fake {
        fn run(&mut self, cmd: &Cmd) -> Result<Output, RunError> {
            self.0.push(cmd.clone());
            let failed = Output {
                status: 1,
                ..Output::default()
            };
            self.1.map(Output::ok).ok_or(RunError::Status(failed))
        }
    }

    fn vars(set: &'static [(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        move |name| {
            let found = set.iter().find(|(key, _)| *key == name);
            found.map(|(_, value)| value.into())
        }
    }

    #[test]
    fn an_engine_that_cannot_be_built_stops_the_build() {
        let home = vars(&[("HOME", "/h"), ("GHOSTTY_DIR", "")]);
        let mut works = Fake(Vec::new(), Some("/engine\n"));
        assert_eq!(host(&mut works, &home).unwrap(), "/engine");
        let expected = [
            "bun",
            "tools/main.ts",
            "blood-engine",
            "/h/.cache/phux/blood",
        ];
        assert_eq!(works.0[0].argv, expected);
        assert!(works.0[0].check);
        assert!(host(&mut Fake(Vec::new(), None), &home).is_err());
        for silent in ["", "\n", "/engine\nnoise\n"] {
            assert!(host(&mut Fake(Vec::new(), Some(silent)), &home).is_err());
        }
    }

    #[test]
    fn a_built_engine_is_used_and_an_override_is_refused() {
        let mut unused = Fake(Vec::new(), None);
        let built = vars(&[("GHOSTTY_DIR", "/built")]);
        assert_eq!(host(&mut unused, &built).unwrap(), "/built");
        let source = vars(&[("GHOSTTY_DIR", "/built"), ("GHOSTTY_SOURCE_DIR", "/zig")]);
        let error = host(&mut unused, &source).unwrap_err();
        assert!(error.to_string().contains("GHOSTTY_SOURCE_DIR"));
        assert!(unused.0.is_empty());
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
    fn an_app_with_the_engine_needs_its_notice() {
        let dir = tempfile::tempdir().unwrap();
        let (app, bare) = (dir.path().join("app"), dir.path().join("bare"));
        std::fs::write(&app, b"\0write.blood:91\0").unwrap();
        std::fs::write(&bare, "crates only\n").unwrap();
        let repository = crate::paths::repo().join("THIRD-PARTY-NOTICES.md");
        let mut system = crate::process::System;
        noticed(&mut system, &repository, &app).unwrap();
        assert!(noticed(&mut system, &bare, &app).is_err());
        noticed(&mut system, &bare, &bare).unwrap();
    }

    #[test]
    fn a_target_is_named_and_the_cache_can_move() {
        let cache = vars(&[("HOME", "/h"), ("XDG_CACHE_HOME", "/c")]);
        let command = command(Some("ios-arm64"), &cache).unwrap();
        assert_eq!(command[3..], ["/c/phux/blood", "ios-arm64"]);
        assert!(super::command(None, &vars(&[])).is_err());
    }
}
