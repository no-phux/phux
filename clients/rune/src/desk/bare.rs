//! The bare window: one pane with the terminal UI in it and none of the
//! window's chrome.
//!
//! Its command starts a session of its own whose only pane runs
//! `phux attach` back into the session the window was showing. The terminal
//! UI drives the real session; its pane lives apart, so it never draws
//! itself. Detaching ends the session, and the window goes back where it was.

use phux_client_core::layout::LayoutNode;
use phux_client_runtime::Client;
use phux_client_runtime::control::Topology;

use super::{Desk, NoticeKind};

/// The bare window's session, and the one it attaches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bare {
    pub session: String,
    pub(super) key: Option<phux_protocol::ids::SessionKey>,
    origin: String,
}

impl Bare {
    #[cfg(test)]
    pub(crate) fn test(session: &str, origin: &str) -> Self {
        Self {
            session: session.to_owned(),
            key: None,
            origin: origin.to_owned(),
        }
    }
}

/// Runs on the pane's host, where Rune's own lookup can't reach: a GUI app's
/// `PATH` is minimal, so the usual install locations come first. The pane is
/// this server's own, so attaching to it is nesting by intent.
const SCRIPT: &str = r#"export PHUX_ALLOW_NESTED=1
for p in "$1" "$HOME/.local/bin/phux" /opt/homebrew/bin/phux /usr/local/bin/phux "$HOME/.cargo/bin/phux"; do
  [ -n "$p" ] && [ -x "$p" ] && exec "$p" attach "$2"
done
exec phux attach "$2""#;

/// The pane's argv: the terminal UI attached to `origin`, trying `phux`
/// (this window's CLI, when the pane runs on this computer) first.
pub(super) fn command(phux: Option<&str>, origin: &str) -> Vec<String> {
    let argv = [
        "/bin/sh",
        "-c",
        SCRIPT,
        "phux-bare",
        phux.unwrap_or(""),
        origin,
    ];
    argv.map(str::to_owned).to_vec()
}

/// `stem`, or the first `stem-N` no session has.
fn unused_name(topology: Option<&Topology>, stem: &str) -> String {
    let taken = |name: &str| topology.is_some_and(|t| t.session_named(name).is_some());
    if !taken(stem) {
        return stem.to_owned();
    }
    // One more candidate than there are sessions: one of them is free.
    let sessions = topology.map_or(0, |t| t.sessions.len());
    (2..=sessions + 2)
        .map(|n| format!("{stem}-{n}"))
        .find(|name| !taken(name))
        .unwrap_or_else(|| stem.to_owned())
}

/// The saved name of the scene the window cuts over with.
const SCENE_PREF: &str = "bare_scene";

impl Desk {
    /// Into the bare window, or back out of it, behind the chosen scene:
    /// the window is covered, switched, and shown again. With no scene, or
    /// where nothing would switch, it happens at once.
    pub fn toggle_bare(&mut self) {
        if self.features.scenes.cutting() {
            return;
        }
        let entering = self.bare.is_none();
        let scene = self.bare_scene();
        let plays = self.phone.is_none() && self.connection.client.is_some();
        if !(plays
            && self
                .features
                .scenes
                .cover(scene.as_deref(), entering, self.clock))
        {
            self.switch_bare();
        }
    }

    /// The switch itself, with nothing drawn over it.
    pub(crate) fn switch_bare(&mut self) {
        if self.bare.is_some() {
            self.leave_bare();
        } else {
            self.enter_bare();
        }
    }

    /// The scene the person chose for the cut, by name, if they chose one.
    pub(crate) fn bare_scene(&self) -> Option<String> {
        self.prefs.get::<String>(SCENE_PREF)
    }

    /// Keep `name` as the scene the cut plays.
    pub(crate) fn choose_bare_scene(&mut self, name: &str) {
        let _ = self.prefs.set(SCENE_PREF, name);
    }

    /// Whether a switch has landed: out, the window is home; in, the
    /// terminal UI's own pane is the one shown and has a frame to draw. A
    /// switch that was refused has landed too.
    pub(crate) fn bare_settled(&self, entering: bool) -> bool {
        let Some(bare) = &self.bare else { return true };
        let (Some(client), Some(topology)) = (&self.connection.client, &self.connection.topology)
        else {
            return false;
        };
        let selected = client.selected_session();
        let shown = topology.sessions.iter().find(|s| Some(s.id) == selected);
        let Some(LayoutNode::Leaf(pane)) = &self.connection.layout else {
            return false;
        };
        entering
            && bare.key.is_some()
            && shown.is_some_and(|s| s.key == bare.key)
            && self
                .view_of(pane)
                .and_then(|view| client.acquire_view(view))
                .is_some()
    }

    fn enter_bare(&mut self) {
        if self.phone.is_some() || self.connection.client.is_none() {
            return;
        }
        let Some(origin) = self.selected_session_name() else {
            return self.say(NoticeKind::Info, "Open a session first.");
        };
        let session = unused_name(self.connection.topology.as_ref(), "tui");
        // Rune's CLI is only this computer's.
        let local = self.machines.current.is_none();
        let phux = self.launch.phux.as_ref().filter(|_| local);
        let phux = phux.and_then(|path| path.to_str());
        let argv = command(phux, &origin);
        self.create_session_running(session.clone(), Some(argv));
        if self.link.creating.is_some() {
            self.bare = Some(Bare {
                session,
                origin,
                key: None,
            });
        }
    }

    /// End the bare session; `settle_bare` takes the window home once it's
    /// gone. While it is still being made there is nothing to end yet, and
    /// forgetting it would land the window in it with its chrome.
    fn leave_bare(&mut self) {
        let Some(bare) = &self.bare else { return };
        if self.connection.pending_session.as_ref() == Some(&bare.session) {
            return;
        }
        let key = bare.key;
        let (Some(client), Some(key)) = (&self.connection.client, key) else {
            self.bare = None;
            return;
        };
        if let Err(error) = client.with_control(|control| control.kill_session(key)) {
            self.bare = None;
            self.say(NoticeKind::Error, format!("Session not closed: {error}"));
        }
    }

    /// Whether the bare window just sent the window home. It ends when its
    /// session does, or when the user switches away from it.
    pub(super) fn settle_bare(&mut self, client: &Client) -> bool {
        if self.connection.pending_session.is_some() {
            return false;
        }
        let (Some(bare), Some(topology)) = (&self.bare, &self.connection.topology) else {
            return false;
        };
        let selected = client.selected_session();
        let selected = topology.sessions.iter().find(|s| Some(s.id) == selected);
        if selected.is_some_and(|s| bare.key.is_none() || s.key == bare.key) {
            return false;
        }
        let origin = (selected.is_none() && topology.session_named(&bare.origin).is_some())
            .then(|| bare.origin.clone());
        self.bare = None;
        let Some(origin) = origin else { return false };
        self.connection.select_named_session(client, &origin)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_script_runs_the_named_cli_with_the_session() {
        let dir = std::env::temp_dir().join(format!("phux-bare-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("phux");
        std::fs::write(&fake, "#!/bin/sh\necho \"$PHUX_ALLOW_NESTED $*\"\n").unwrap();
        std::process::Command::new("chmod")
            .args(["+x", fake.to_str().unwrap()])
            .status()
            .unwrap();
        let argv = command(fake.to_str(), "my session");
        let out = std::process::Command::new(&argv[0])
            .args(&argv[1..])
            .output()
            .unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "1 attach my session\n"
        );
    }

    #[test]
    fn names_skip_sessions_that_exist() {
        use phux_client_runtime::control::SessionDescriptor;

        let session = |id, name: &str| SessionDescriptor {
            members: 1,
            ..crate::test_support::server::bare_session(id, name)
        };
        let topology =
            crate::desk::topology(vec![session(1, "tui"), session(2, "tui-2")], Vec::new());
        assert_eq!(unused_name(None, "tui"), "tui");
        assert_eq!(unused_name(Some(&topology), "tui"), "tui-3");
        assert_eq!(unused_name(Some(&topology), "work"), "work");
    }
}
