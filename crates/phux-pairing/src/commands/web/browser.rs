//! Opening the page. A program's arguments can be read by every user of a
//! computer, so the browser is given a file that leads to the address, and
//! never the address.

use std::io::{self, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;

/// The file, for as long as nobody came.
pub(super) struct Browser {
    file: PathBuf,
}

impl Drop for Browser {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.file);
    }
}

impl Browser {
    /// `None` where there is no screen, or it could not be done: the address
    /// has been printed.
    pub(super) fn open(address: &str) -> Option<Self> {
        let opener = opener(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))?;
        let directory = phux_config::instance::runtime_dir();
        let file = directory.join(format!("web-{}.html", std::process::id()));
        write(&file, address).ok()?;
        let this = Self { file };
        let mut child = tokio::process::Command::new(opener)
            .arg(&this.file)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        tokio::spawn(async move { child.wait().await });
        Some(this)
    }
}

/// Over ssh the screen here is not the person's.
fn opener(is_set: impl Fn(&str) -> bool) -> Option<&'static str> {
    if is_set("SSH_CONNECTION") {
        return None;
    }
    if cfg!(target_os = "macos") {
        return Some("open");
    }
    (is_set("DISPLAY") || is_set("WAYLAND_DISPLAY")).then_some("xdg-open")
}

/// Nobody else may read it, and nothing that is there already is written to.
fn write(file: &Path, address: &str) -> io::Result<()> {
    // One of a process that had this number before.
    let _ = std::fs::remove_file(file);
    let mut to = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(file)?;
    // Nothing in an address needs escaping (`super::address`).
    write!(
        to,
        "<!doctype html><title>phux</title><meta name=\"referrer\" content=\"no-referrer\">\
         <meta http-equiv=\"refresh\" content=\"0;url={address}\">"
    )
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    #[test]
    fn the_way_there_is_a_file_that_only_its_owner_reads() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let file = directory.path().join("web.html");
        write(&file, "http://127.0.0.1:9/#token=00")?;
        let mode = std::fs::metadata(&file)?.permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        let text = std::fs::read_to_string(&file)?;
        assert!(text.contains("url=http://127.0.0.1:9/#token=00\""));
        drop(Browser { file: file.clone() });
        assert!(!file.exists());
        Ok(())
    }

    #[test]
    fn nothing_is_opened_on_a_screen_that_nobody_is_at() {
        assert_eq!(opener(|_| true), None);
        assert_eq!(
            opener(|_| false),
            cfg!(target_os = "macos").then_some("open")
        );
        assert!(opener(|name| name == "DISPLAY").is_some());
    }
}
