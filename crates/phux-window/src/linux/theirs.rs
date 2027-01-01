//! The screen of whoever sits at a computer with Linux.

use std::ffi::OsString;
use std::future::{Ready, pending, ready};
use std::io::{Error, Result};
use std::path::{Path, PathBuf};

use phux_resource::creator::{Call, CallFailed, Start, Stop};
use phux_tile::Voice;

use super::keys::Keyboard;
use super::wayland::Screen;
use crate::declare::{OUTPUTS, Of, WINDOW};
use crate::desk::Joined;
use crate::view::View;

/// What is known of it beside its pictures: nothing. Its compositor says no more.
#[derive(Debug)]
pub(crate) struct Theirs;

#[expect(
    clippy::unused_self,
    clippy::unused_async,
    clippy::unnecessary_wraps,
    reason = "a Mac has more to do here"
)]
impl Theirs {
    /// The compositor says when it is gone.
    pub(crate) async fn gone(&self) -> Error {
        pending().await
    }

    pub(crate) const fn may_act(&self) -> std::result::Result<(), &'static str> {
        Ok(())
    }

    /// Whether that was all to do for `call`.
    pub(crate) fn asked(
        &self,
        _: &View,
        _: u64,
        _: &Call,
    ) -> Ready<std::result::Result<bool, CallFailed>> {
        ready(Ok(false))
    }

    /// It stays as it is.
    pub(crate) async fn ends(self, _: Stop) {}
}

pub(crate) async fn join(start: &Start, _: &Path, voice: &Voice) -> Result<Joined> {
    if start.flavor.as_str() == WINDOW {
        return Err(Error::other(
            "only a Mac shows one window that is open already; `--window screen` shows the whole screen",
        ));
    }
    let Of { of } = serde_json::from_slice(&start.options.bytes)?;
    // A name that says the whole way needs no folder.
    let folder = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    let folder = folder.unwrap_or_default();
    let socket = socket(&folder, std::env::var_os("WAYLAND_DISPLAY"))
        .ok_or_else(|| Error::other("nobody has a screen here: there is no Wayland compositor"))?;
    let keyboard = Keyboard::default();
    let screen = Screen::join(&socket, of.as_deref(), &keyboard.keymap()).await?;
    Ok(Joined {
        view: View::of(screen, keyboard, None, OUTPUTS, voice)?,
        title: of.unwrap_or_else(|| "Screen".to_owned()),
        theirs: Theirs,
    })
}

/// Where the compositor listens. The server may be older than it, and then does
/// not have its name.
fn socket(folder: &Path, name: Option<OsString>) -> Option<PathBuf> {
    if let Some(name) = name.filter(|name| !name.is_empty()) {
        return Some(folder.join(name));
    }
    let all = std::fs::read_dir(folder).ok()?.flatten();
    let all = all.map(|entry| entry.path()).filter(|path| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let number = name.strip_prefix("wayland-");
        number.is_some_and(|number| number.parse::<u32>().is_ok())
            && std::os::unix::net::UnixStream::connect(path).is_ok()
    });
    all.min()
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;

    use super::socket;

    #[test]
    fn a_compositor_is_found_without_its_name() -> std::io::Result<()> {
        let folder = tempfile::tempdir()?;
        let at = |name: &str| folder.path().join(name);
        assert_eq!(socket(folder.path(), None), None);
        // One that is gone leaves its socket behind.
        drop(UnixListener::bind(at("wayland-0"))?);
        std::fs::write(at("wayland-1.lock"), "")?;
        let _is_there = UnixListener::bind(at("wayland-1"))?;
        assert_eq!(socket(folder.path(), None), Some(at("wayland-1")));
        let named = socket(folder.path(), Some("wayland-7".into()));
        assert_eq!(named, Some(at("wayland-7")));
        Ok(())
    }
}
