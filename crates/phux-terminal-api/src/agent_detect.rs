//! Reports cross the engine boundary; detection algorithms do not.

pub use phux_agent_rules::DetectedState;
pub type LiveSessionProbe = std::rc::Rc<dyn Fn() -> bool>;

#[expect(
    clippy::struct_excessive_bools,
    reason = "a wire record of independent facts about the pane's tty"
)]
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PaneOccupant {
    pub foreground: String,
    pub is_pane_shell: bool,
    pub background: bool,
    /// The tty is reading a password (echo off, line mode): a client holds
    /// the keyboard away from other apps while it types into this pane.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub password: bool,
    /// The tty is in line mode: the foreground reads whole lines (a shell
    /// running `read`), not keys (a line editor at its prompt).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub line_mode: bool,
    /// The icon a program in the pane set; the server fills it in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// The foreground is a shell or interpreter running some program
    /// (`sh phux-agent-wrap.sh -- mybot`), not the pane's own shell: its
    /// name says nothing, so the server names the pane after the agent
    /// declared there instead. Never on the wire.
    #[serde(skip)]
    pub host: bool,
    /// The foreground process group. Never on the wire.
    #[serde(skip)]
    pub group: i32,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentReport {
    pub kind: String,
    pub name: String,
    pub state: DetectedState,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentDetectEvent {
    Occupant(PaneOccupant),
    State(AgentReport),
    Reidentified {
        kind: String,
        name: String,
    },
    AskSentinel(Option<phux_agent_session::asked::AskedPayload>),
    Retract,
    /// The icon a program set over OSC 1337 `phux_icon`; `None` clears it.
    Icon(Option<String>),
    /// The TCP ports the pane's process tree listens on changed; `None`
    /// once they can no longer be read.
    Ports(Option<phux_core::process::PortsRecord>),
}
/// A desktop notification a program asked for (OSC 9 or OSC 777), as lossy
/// UTF-8. The server decides whether it becomes the pane's note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgramNote {
    pub title: String,
    pub body: String,
}
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct ProgramStatusRecord {
    pub id: String,
    pub state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub msg: Option<String>,
}
