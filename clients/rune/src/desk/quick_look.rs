//! ⌘Y previews the file a path in the output names: the selection's first
//! line, else the name under the pointer (spaces and all,
//! [`crate::links::path_at`]), resolved against the pane's cwd.
//!
//! The preview is the system's own panel (`crate::quick_look::panel`), as
//! Finder shows it; `qlmanage -p` stands in where that panel can't be had.

use std::path::Path;
use std::process::{Command, Stdio};

use phux_protocol::ids::ResourceId;

use super::input::selection::Selected;
use super::{Desk, NoticeKind};

impl Desk {
    pub fn quick_look(&mut self) {
        // A second ⌘Y closes the preview, as space does in Finder.
        #[cfg(target_os = "macos")]
        if crate::quick_look::panel::showing() {
            return crate::quick_look::panel::close();
        }
        if let Some(mut open) = self.pointer.quick_look.take()
            && matches!(open.try_wait(), Ok(None))
        {
            let _ = open.kill();
            let _ = open.wait();
            return;
        }
        let Some(target) = self.quick_look_target() else {
            return self.say(
                NoticeKind::Info,
                "Select a file path or point at one, then press ⌘Y.",
            );
        };
        let path = match target {
            Target::Remote => {
                return self.say(
                    NoticeKind::Error,
                    "That file is on another host, so it can't be previewed here.",
                );
            }
            Target::Found(path) => path,
            Target::Text(terminal, text) => {
                let cwd = self.pane_cwd(&terminal);
                let Some(path) = crate::quick_look::resolve(&text, cwd.as_deref().map(Path::new))
                else {
                    return self.say(
                        NoticeKind::Info,
                        format!("There's no file called {text} here."),
                    );
                };
                path
            }
        };
        #[cfg(target_os = "macos")]
        if crate::quick_look::panel::show(vec![path.clone()]) {
            return;
        }
        let preview = Command::new("qlmanage")
            .arg("-p")
            .arg(&path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        match preview {
            Ok(child) => self.pointer.quick_look = Some(child),
            Err(error) => self.say(
                NoticeKind::Error,
                format!("Couldn't preview {}: {error}", path.display()),
            ),
        }
    }

    /// What ⌘Y previews: the selection's text in its pane, or the file the
    /// pointer is on. Pointing at no file is the selection's text, too: the
    /// word under the pointer, so the notice can name what wasn't found.
    fn quick_look_target(&self) -> Option<Target> {
        if let Selected::Text(text) = self.selected() {
            let line = text.lines().map(str::trim).find(|l| !l.is_empty())?;
            let terminal = self.keyboard()?.0.clone();
            if self.remote(&terminal) {
                return Some(Target::Remote);
            }
            return Some(Target::Text(terminal, line.to_owned()));
        }
        let (terminal, frame, col, row) = self.pointed()?;
        if self.remote(&terminal) {
            return Some(Target::Remote);
        }
        if let Some((_, path)) = self.local_file_at(&terminal, &frame, col, row) {
            return Some(Target::Found(path));
        }
        let word = crate::links::word_at(&frame, col, row)?;
        Some(Target::Text(terminal, word.url))
    }
}

/// What ⌘Y found to preview.
enum Target {
    /// A file under the pointer, on this machine.
    Found(std::path::PathBuf),
    /// Text naming a file in a pane, not yet resolved.
    Text(ResourceId, String),
    /// A pane on another machine, whose files aren't here.
    Remote,
}
