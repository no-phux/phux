//! Finding a browser and starting it.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use tokio::process::{Child, ChildStdin, ChildStdout, Command};

use crate::declare::Options;

/// A started browser, its debugging pipe, and where it says what went wrong.
#[derive(Debug)]
pub(crate) struct Browser {
    pub(crate) child: Child,
    pub(crate) to: ChildStdin,
    pub(crate) from: ChildStdout,
}

/// The file in a page's folder that has what its browser complains of.
const LOG: &str = "browser.log";

/// A shell moves the pipe to where the browser looks for it: Rust has no safe
/// way to give a child any file but its first three.
const TO_3_AND_4: &str = r#"exec "$@" 3<&0 4>&1 0</dev/null 1>&2"#;

/// Start the browser that `options` asks for, with a profile of its own in
/// `home`.
pub(crate) fn start(options: &Options, home: &Path) -> Result<Browser, String> {
    let program = find(&options.browser, &paths())?;
    let broken = |why: std::io::Error| format!("{} does not start: {why}", program.display());
    let log = std::fs::File::create(home.join(LOG)).map_err(broken)?;
    let mut child = Command::new("/bin/sh")
        .args(["-c", TO_3_AND_4, "sh"])
        .arg(&program)
        .args(arguments(home))
        .args(&options.args)
        .arg("about:blank")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(log)
        .kill_on_drop(true)
        .spawn()
        .map_err(broken)?;
    match (child.stdin.take(), child.stdout.take()) {
        (Some(to), Some(from)) => Ok(Browser { child, to, from }),
        _ => Err("it has no pipe".to_owned()),
    }
}

/// Why it went away while it was starting, in its own words.
pub(crate) fn complaint(home: &Path) -> String {
    let log = std::fs::read_to_string(home.join(LOG)).unwrap_or_default();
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

/// Where a browser of this name may be.
fn candidates(name: &str) -> Vec<String> {
    if name.contains('/') {
        return vec![name.to_owned()];
    }
    let known: &[&str] = match name.to_ascii_lowercase().as_str() {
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
    };
    let known = if known.is_empty() {
        vec![name]
    } else {
        known.to_vec()
    };
    let all = known.into_iter();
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
    use super::{complaint, find};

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
        let log = "noise\n[9:9:1226/06.1:FATAL:content/zygote.cc:145] No usable sandbox!\nmore";
        std::fs::write(dir.path().join(super::LOG), log)?;
        assert_eq!(complaint(dir.path()), "No usable sandbox!");
        Ok(())
    }
}
