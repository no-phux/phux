//! The populated window the galleries paint and the motion gate plays:
//! three sessions, agents in every state the wire carries, the first
//! terminal on screen with real output.

use phux_client_core::layout::{LayoutNode, SplitDir};
use phux_client_runtime::control::{Event, Topology};
use phux_protocol::ids::ResourceId;

use super::server::{self, agent, pane, session};
use super::terminal::Replica;
use crate::desk::Desk;

/// What the first terminal shows: an agent at work, asking a question.
pub(crate) const SCREEN: &str = "\x1b[2J\x1b[H\x1b[1;38;5;208m✻\x1b[0m Welcome to \x1b[1mClaude Code\x1b[0m\r\n\r\n\
\x1b[2m> \x1b[0mrestyle the sidebar on rune-kit\r\n\r\n\
\x1b[38;5;245m⏺\x1b[0m Reading \x1b[1mclients/rune/src/ui/sidebar.rs\x1b[0m\r\n\
\x1b[38;5;245m⏺\x1b[0m Running \x1b[1mcargo test --locked\x1b[0m\r\n\
   Compiling phux-rune v0.1.0\r\n\
    Finished `test` profile [unoptimized + debuginfo] target(s) in 41.2s\r\n\
     Running unittests src/lib.rs\r\n\
test ui::gallery_tests::the_gallery_paints ... \x1b[32mok\x1b[0m\r\n\
test result: \x1b[32mok\x1b[0m. 1412 passed; 0 failed; 3 ignored\r\n\r\n\
\x1b[38;5;214m?\x1b[0m Commit these changes? \x1b[2m(y/n)\x1b[0m ";

/// The scene before a window shows it: the desk with its terminals, and
/// what the server says once the embedded client's own report is in.
pub(crate) struct Scene {
    pub desk: Desk,
    /// The terminals' server, to feed them output.
    #[allow(dead_code)]
    pub replica: Replica,
    pub topology: Topology,
    pub agents: Vec<Event>,
}

impl Scene {
    /// Three sessions named through `say`; the first terminal split beside
    /// the second when `split`, the first keeping the keyboard.
    pub(crate) fn new(say: impl Fn(&str) -> String, split: bool) -> Self {
        Self::on(Replica::new(120, 40, if split { 2 } else { 1 }), say, split)
    }

    /// Let the embedded client report its own graph before the scene replaces it.
    /// The caller decides how many frames to settle after arrival.
    pub(crate) fn window(self, phone: bool) -> rune::Runtime<Desk> {
        let size = if phone { super::PHONE } else { super::GALLERY };
        let mut rt = super::app(self.desk.with_phone(phone), size, super::SCALE);
        rt.frame(0.0);
        rt.update(Self::arrive(self.topology, self.agents));
        rt
    }

    /// [`Self::new`] on a server that serves the organization, which can
    /// hold the first session's arrangement (`arranged::arrange`).
    pub(crate) fn organized(say: impl Fn(&str) -> String, split: bool) -> Self {
        Self::on(
            Replica::durable(120, 40, if split { 2 } else { 1 }),
            say,
            split,
        )
    }

    /// [`Self::organized`] split, over `terminals` terminals: room for an
    /// arrangement whose tabs hold more than the split's two.
    #[cfg(all(test, feature = "opencode-view"))]
    pub(crate) fn organized_over(terminals: u32, say: impl Fn(&str) -> String) -> Self {
        Self::on(Replica::durable(120, 40, terminals), say, true)
    }

    fn on(mut replica: Replica, say: impl Fn(&str) -> String, split: bool) -> Self {
        replica.feed(SCREEN);
        let mut desk = super::window();
        replica.show(&mut desk);
        // Attached, as a real window's link is once it is up: the
        // hermetic window never runs the poll that would say so, and its
        // title bar would read `Connecting…` for ever.
        desk.connection.status = phux_client_runtime::control::Status::Attached;
        if split {
            let second = ResourceId::local(2);
            desk.connection
                .others
                .insert(second.clone(), Some(replica.views[1]));
            desk.connection.layout = Some(LayoutNode::Split {
                dir: SplitDir::Horizontal,
                ratio: 0.5,
                left: Box::new(LayoutNode::Leaf(replica.terminal.clone())),
                right: Box::new(LayoutNode::Leaf(second)),
            });
        }
        let t = |s: &str| say(s);
        let (phux, website, mobile) = (
            session(1, t("phux"), 1),
            session(2, t("website"), 2),
            session(3, t("phux-mobile"), 3),
        );
        let panes = vec![
            pane(1, &phux, t("restyle sidebar"), Some("~/workspace/phux")),
            pane(2, &phux, t("cargo test"), Some("~/workspace/phux")),
            pane(3, &phux, t("review #2617"), Some("~/workspace/phux")),
            pane(4, &website, t("docs build"), Some("~/workspace/website")),
            pane(5, &website, "zsh", Some("~/workspace/website")),
            pane(
                6,
                &mobile,
                t("ios snapshots"),
                Some("~/workspace/phux-mobile"),
            ),
            pane(
                7,
                &mobile,
                t("android build"),
                Some("~/workspace/phux-mobile"),
            ),
        ];
        let mut topology = crate::desk::topology(vec![phux, website, mobile], panes);
        server::terminal_resources(&mut topology);
        let agents = vec![
            agent(1, "claude", "working"),
            agent(3, "codex", "blocked"),
            agent(4, "claude", "done"),
            agent(6, "opencode", "working"),
            agent(7, "gemini", "idle"),
        ];
        Self {
            desk,
            replica,
            topology,
            agents,
        }
    }

    /// What the server says, applied: the embedded client reports its own
    /// one-terminal graph on a window's first frame, and this replaces it.
    pub(crate) fn arrive(
        topology: Topology,
        agents: Vec<Event>,
    ) -> impl FnOnce(&mut Desk, &mut rune::Tx) {
        move |d, _| {
            d.connection.topology = Some(topology);
            for event in &agents {
                d.activities.apply(event, &[]);
            }
        }
    }
}
