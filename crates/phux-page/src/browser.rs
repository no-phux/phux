//! Finding a browser and starting it.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::rc::Rc;

use phux_tile::{Program, complaints, log};
use tokio::process::{ChildStdin, ChildStdout, Command};

use crate::address::RULE;

/// The program that shows pages and its arguments, or nothing for the one found.
///
/// It is asked at each start of a page, and answers from
/// the settings of the person whose pages these are.
pub type Settings = Rc<dyn Fn() -> Result<Vec<String>, String>>;

/// A started browser and its debugging pipe.
#[derive(Debug)]
pub(crate) struct Browser {
    pub(crate) program: Program,
    pub(crate) to: ChildStdin,
    pub(crate) from: ChildStdout,
}

/// A shell moves the pipe to where the browser looks for it: Rust has no safe
/// way to give a child any file but its first three.
const TO_3_AND_4: &str = r#"exec "$@" 3<&0 4>&1 0</dev/null 1>&2"#;

/// Start the browser that `command` names, or the one that is found, with a
/// profile of its own in `home` and `more` arguments.
pub(crate) fn start(command: &[String], home: &Path, more: &[&str]) -> Result<Browser, String> {
    let (name, args) = command
        .split_first()
        .map_or(("", &[][..]), |(name, args)| (name.as_str(), args));
    let program = find(name, &paths())?;
    let broken = |why: std::io::Error| format!("{} does not start: {why}", program.display());
    let log = log(home).map_err(broken)?;
    let profile = home.join("profile").join("Default");
    std::fs::create_dir_all(&profile).map_err(broken)?;
    std::fs::write(profile.join("Preferences"), RULE).map_err(broken)?;
    let mut command = Command::new("/bin/sh");
    command
        .args(["-c", TO_3_AND_4, "sh"])
        .arg(&program)
        .args(args)
        // The last word on each is ours.
        .args(arguments(home))
        .args(more)
        .arg("about:blank")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(log);
    let mut program = Program::start(&mut command).map_err(broken)?;
    let child = program.child();
    let (to, from) = (child.stdin.take(), child.stdout.take());
    match (to, from) {
        (Some(to), Some(from)) => Ok(Browser { program, to, from }),
        _ => Err("it has no pipe".to_owned()),
    }
}

/// Why it went away while it was starting, in its own words.
pub(crate) fn complaint(home: &Path) -> String {
    let log = complaints(home);
    let fatal = log.lines().find_map(|line| line.split_once(":FATAL:"));
    fatal.map_or_else(
        || "the browser ended before it showed a page".to_owned(),
        |(_, said)| {
            said.split_once("] ")
                .map_or(said, |(_, why)| why)
                .to_owned()
        },
    )
}

/// It draws nothing on this computer's screen, asks nothing, and goes on
/// drawing though no window is in front.
fn arguments(home: &Path) -> Vec<String> {
    let mut profile = "--user-data-dir=".to_owned();
    profile.push_str(&home.join("profile").to_string_lossy());
    let fixed = [
        "--headless=new",
        "--remote-debugging-pipe",
        "--no-first-run",
        "--no-default-browser-check",
        "--hide-crash-restore-bubble",
        "--disable-backgrounding-occluded-windows",
        "--disable-renderer-backgrounding",
        // The profile goes with the page, so its cookies need no key from the
        // system: without a keyring that takes half a minute, and on a Mac it asks.
        "--password-store=basic",
        "--use-mock-keychain",
    ];
    let fixed = fixed.into_iter().map(str::to_owned);
    fixed.chain([profile]).collect()
}

fn paths() -> Vec<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path).collect()
}

fn find(name: &str, paths: &[PathBuf]) -> Result<PathBuf, String> {
    let found = candidates(name).into_iter().find_map(|candidate| {
        let candidate = PathBuf::from(candidate);
        if candidate.components().count() > 1 {
            return candidate.is_file().then_some(candidate);
        }
        let mut all = paths.iter().map(|path| path.join(&candidate));
        all.find(|path| path.is_file())
    });
    found.ok_or_else(|| {
        let what = if name.is_empty() {
            "Chrome or Chromium"
        } else {
            name
        };
        format!("there is no {what} on this computer")
    })
}

/// Whether `name` is what people call a browser that can show pages.
#[must_use]
pub fn is_browser(name: &str) -> bool {
    !known(name).is_empty()
}

fn known(name: &str) -> &'static [&'static str] {
    match name.to_ascii_lowercase().as_str() {
        "" => &[
            "Google Chrome",
            "Chromium",
            "google-chrome",
            "google-chrome-stable",
            "chromium",
            "chromium-browser",
        ],
        "chrome" | "google chrome" | "google-chrome" => {
            &["Google Chrome", "google-chrome", "google-chrome-stable"]
        }
        "chromium" => &["Chromium", "chromium", "chromium-browser"],
        _ => &[],
    }
}

/// Where a browser of this name may be.
fn candidates(name: &str) -> Vec<String> {
    if name.contains('/') {
        return vec![name.to_owned()];
    }
    let known = known(name);
    let known = if known.is_empty() { &[name] } else { known };
    let all = known.iter().copied();
    if cfg!(target_os = "macos") {
        // An app there is a folder.
        all.map(|app| format!("/Applications/{app}.app/Contents/MacOS/{app}"))
            .collect()
    } else {
        all.map(str::to_owned).collect()
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;
    use std::time::Duration;

    use phux_tile::log;
    use tokio::io::AsyncReadExt as _;

    use super::{complaint, find, is_browser, start};

    /// A browser starts a dozen programs, and one that hangs ends none. A pipe
    /// that all of them hold says when the last is gone.
    #[tokio::test]
    async fn all_that_a_browser_started_ends_with_it() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let there = dir.path().join("browser");
        let script = "trap '' TERM; exec 5>\"$0.pipe\"; sleep 60 & echo up >&5; wait";
        std::fs::write(&there, script)?;
        let pipe = dir.path().join("browser.pipe");
        let made = std::process::Command::new("mkfifo").arg(&pipe).status()?;
        assert!(made.success());
        let command = ["/bin/sh".to_owned(), there.to_string_lossy().into_owned()];
        let mut browser = start(&command, dir.path(), &[])?;
        let mut held = tokio::fs::File::open(pipe).await?;
        let mut up = [0; 3];
        held.read_exact(&mut up).await?;
        let ended = browser.program.wait(Duration::ZERO).await;
        assert!(ended.is_some_and(|ended| !ended.success()));
        let mut rest = Vec::new();
        let all = held.read_to_end(&mut rest);
        tokio::time::timeout(Duration::from_secs(20), all).await??;
        Ok(())
    }

    #[test]
    fn a_browser_has_a_name_that_says_so() {
        assert!(is_browser("chromium") && is_browser("Google Chrome"));
        assert!(!is_browser("/bin/sh") && !is_browser("mybrowser"));
    }

    #[test]
    fn a_browser_is_a_path_or_a_program_that_is_there() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let there = dir.path().join("mybrowser");
        std::fs::write(&there, "")?;
        let paths = [dir.path().to_owned()];
        assert_eq!(find(&there.to_string_lossy(), &[]).as_ref(), Ok(&there));
        assert!(find("/no/such", &paths).is_err());
        if cfg!(target_os = "linux") {
            assert_eq!(find("mybrowser", &paths).as_ref(), Ok(&there));
        }
        if cfg!(target_os = "linux") {
            let why = "there is no Chrome or Chromium on this computer".to_owned();
            assert_eq!(find("", &[]), Err(why));
        }
        Ok(())
    }

    #[test]
    fn a_browser_that_ends_at_once_says_why() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        assert_eq!(
            complaint(dir.path()),
            "the browser ended before it showed a page"
        );
        let said = "noise\n[9:9:1226/06.1:FATAL:content/zygote.cc:145] No usable sandbox!\nmore";
        log(dir.path())?.write_all(said.as_bytes())?;
        assert_eq!(complaint(dir.path()), "No usable sandbox!");
        Ok(())
    }
}
