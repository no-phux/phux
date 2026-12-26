//! What an attach asks its server for, over one connection after another.

use phux_client::attach::Dial;
use phux_protocol::wire::frame::AttachTarget;

/// What the next connection asks for.
pub(super) struct Goal<'a> {
    pub(super) target: AttachTarget,
    pub(super) default_name: Option<&'a str>,
    /// The session to begin when nothing is open there and that server, being
    /// older, does not choose one.
    begins: Option<&'a str>,
    began: bool,
}

impl<'a> Goal<'a> {
    pub(super) fn new(dial: &Dial, target: AttachTarget, default_name: Option<&'a str>) -> Self {
        let looks = phux_tui::attach::attach_role().is_viewer();
        let begins = default_name.filter(|_| !looks && !matches!(dial, Dial::Uds(_)));
        Self {
            target,
            default_name,
            begins,
            began: false,
        }
    }

    /// Nothing is open. Whether a session is to be begun: first the one that
    /// the server's config says, then one of this name.
    pub(super) fn begin(&mut self) -> bool {
        let name = if self.began {
            self.begins.take()
        } else {
            self.begins.map(|_| "")
        };
        let Some(name) = name else {
            return false;
        };
        self.began = true;
        self.default_name = None;
        self.target = AttachTarget::CreateIfMissing {
            name: name.to_owned(),
            command: None,
            cwd: None,
        };
        true
    }

    /// The connection was there and is lost. Coming back starts nothing.
    pub(super) fn lost(&mut self) {
        self.begins = None;
        if std::mem::take(&mut self.began) {
            self.target = AttachTarget::Last;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn there() -> Dial {
        Dial::Ssh {
            destination: "box".to_owned(),
            remote_phux: "phux".to_owned(),
            no_server: phux_client::attach::NoServer::Start,
            askpass: None,
        }
    }

    #[test]
    fn a_session_is_begun_once_on_another_computer_and_never_by_coming_back() {
        let mut goal = Goal::new(&there(), AttachTarget::Last, Some("home"));
        for expected in ["", "home"] {
            assert!(goal.begin());
            assert!(
                matches!(&goal.target, AttachTarget::CreateIfMissing { name, .. } if name == expected)
            );
        }
        assert!(!goal.begin());

        let mut goal = Goal::new(&there(), AttachTarget::Last, Some("home"));
        assert!(goal.begin());
        goal.lost();
        assert!(matches!(&goal.target, AttachTarget::Last));
        assert!(!goal.begin());
    }

    #[test]
    fn nothing_is_begun_for_a_name_or_on_this_computer() {
        let named = AttachTarget::ByName("work".to_owned());
        assert!(!Goal::new(&there(), named, None).begin());
        let here = Dial::uds(Path::new("/x"));
        assert!(!Goal::new(&here, AttachTarget::Last, Some("home")).begin());
    }
}
