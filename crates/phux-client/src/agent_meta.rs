//! Typed view of the `phux.agent/v1` L3 metadata record (ADR-0040).
//!
//! `state` and `attention` are OPEN enums: unrecognized values decode to
//! [`AgentMetaState::Unknown`] / [`AgentAttention::Normal`] rather than
//! failing the parse. The `phux.pane-occupant/v1` record and the one
//! available-shell precondition (`phux agent start`, `phux run`) built on it
//! live here too; see [`pane_shell_availability`].

use std::path::Path;
use std::time::Duration;

use phux_core::screen::{ScreenState, SemanticContent};
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::Scope;
use serde::{Deserialize, Serialize};

use crate::attach::connection::{Answer, Connection};

pub use phux_protocol::wire::frame::RESOURCE_AGENT_KEY;
pub use phux_protocol::wire::frame::RESOURCE_ASKED_KEY;
pub use phux_protocol::wire::frame::RESOURCE_PANE_OCCUPANT_KEY;

/// Server-observed foreground process for `phux.pane-occupant/v1`.
#[expect(
    clippy::struct_excessive_bools,
    reason = "a wire record of independent facts about the pane's tty"
)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaneOccupantRecord {
    /// Login-dash-stripped basename of the foreground process.
    pub foreground: String,
    /// Whether it is the pane's original interactive shell.
    pub is_pane_shell: bool,
    /// Something under the pane runs outside the foreground group. Absent
    /// from an older server's record.
    #[serde(default)]
    pub background: bool,
    /// The tty is reading a password (echo off, line mode). Absent from an
    /// older server's record, and while no prompt waits.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub password: bool,
    /// The tty is in line mode: the foreground reads whole lines (a shell
    /// running `read`), not keys (a line editor at its prompt). Absent from
    /// an older server's record, and while nothing reads a line.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub line_mode: bool,
    /// The icon a program in the pane set (`OSC 1337 ; SetUserVar=phux_icon`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

impl PaneOccupantRecord {
    /// Whether whatever asked this pane a question is gone: the pane's own
    /// shell has the foreground and is not reading a line, so a typed answer
    /// would run as a command. A shell running `phux ask … && read x` holds
    /// the foreground while it reads the answer; that asker is still here.
    #[must_use]
    pub const fn asker_gone(&self) -> bool {
        self.is_pane_shell && !self.line_mode
    }
}

/// Parse a `phux.pane-occupant/v1` value. Malformed or future-incompatible
/// records are absent evidence, never an available-shell answer.
#[must_use]
pub fn parse_pane_occupant(bytes: &[u8]) -> Option<PaneOccupantRecord> {
    let value: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    if !value.is_object() {
        return None;
    }
    let record: PaneOccupantRecord = serde_json::from_value(value).ok()?;
    if record.foreground.is_empty()
        || record.foreground.chars().any(char::is_control)
        || record.foreground.contains('/')
    {
        return None;
    }
    Some(record)
}

// The available-shell precondition: the server-published occupant record is
// the process truth; OSC-133 marks are a conservative cross-check (a mark on
// the cursor row corroborates, marks elsewhere prove the screen is busy).

/// How long [`read_pane_occupant`] waits for the record: the detector's
/// first 500 ms tick, without an unbounded preflight on older servers.
pub const PANE_OCCUPANT_WAIT: Duration = Duration::from_millis(650);

/// What the client-side OSC-133 check could establish.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellCheck {
    /// An OSC-133 `Prompt`/`Input` mark sits on the cursor's row: whatever
    /// holds the screen right now is a shell command line.
    AtPrompt,
    /// Marks exist, but not on the cursor's row: something else has the screen.
    NotAtPrompt,
    /// No marks or no cursor: shell integration is probably off.
    Unanswerable,
}

impl ShellCheck {
    /// The wire word for `--json`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AtPrompt => "at-prompt",
            Self::NotAtPrompt => "not-at-prompt",
            Self::Unanswerable => "unanswerable",
        }
    }
}

/// Evaluate the OSC-133 check against one screen. Scoped to the cursor's
/// row: a stale prompt mark further up is also present while a build runs.
#[must_use]
pub fn shell_check(screen: &ScreenState) -> ShellCheck {
    let Some(cells) = screen.cells.as_ref() else {
        return ShellCheck::Unanswerable;
    };
    let marked: Vec<&phux_core::screen::CellInfo> = cells
        .iter()
        .filter(|cell| {
            matches!(
                cell.semantic,
                Some(SemanticContent::Input | SemanticContent::Prompt)
            )
        })
        .collect();
    if marked.is_empty() {
        return ShellCheck::Unanswerable;
    }
    let Some(cursor) = screen.cursor.as_ref() else {
        return ShellCheck::Unanswerable;
    };
    if marked.iter().any(|cell| cell.row == cursor.y) {
        ShellCheck::AtPrompt
    } else {
        ShellCheck::NotAtPrompt
    }
}

/// Whether a pane may be typed a shell command line, and why not when not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellAvailability {
    /// A shell is in the foreground; the command line is safe to submit.
    Available,
    /// The server observed this non-shell foreground process.
    BusyProcess(String),
    /// OSC-133 marks prove something other than the prompt has the screen.
    BusyScreen,
    /// Neither source answered; fail closed.
    Unanswerable,
}

/// Combine the occupant record with the OSC-133 reading. A missing screen
/// cannot erase a server observation, and is never evidence of safety.
#[must_use]
pub fn shell_availability(
    occupant: Option<&PaneOccupantRecord>,
    screen: ShellCheck,
) -> ShellAvailability {
    if let Some(occupant) = occupant
        && !occupant.is_pane_shell
    {
        return ShellAvailability::BusyProcess(occupant.foreground.clone());
    }
    match screen {
        ShellCheck::AtPrompt => ShellAvailability::Available,
        ShellCheck::NotAtPrompt => ShellAvailability::BusyScreen,
        ShellCheck::Unanswerable if occupant.is_some() => ShellAvailability::Available,
        ShellCheck::Unanswerable => ShellAvailability::Unanswerable,
    }
}

/// The available-shell precondition for `terminal`, from two side-effect-free
/// reads; fails closed when neither answers.
pub async fn pane_shell_availability(socket: &Path, terminal: &ResourceId) -> ShellAvailability {
    pane_shell_reading(socket, terminal).await.1
}

/// [`pane_shell_availability`] plus the occupant record it read, for a
/// caller that also needs to know which shell it will be typing into.
pub async fn pane_shell_reading(
    socket: &Path,
    terminal: &ResourceId,
) -> (Option<PaneOccupantRecord>, ShellAvailability) {
    let mut occupant = read_pane_occupant(socket, terminal).await;
    // The record is the detector's last tick, not a live reading: a job that
    // has just exited (`make`, a `( ... )` subshell) can hold it for one tick
    // after the shell is back. Only a busy reading that outlives a tick refuses.
    let until = tokio::time::Instant::now() + PANE_OCCUPANT_WAIT;
    while occupant.as_ref().is_some_and(|o| !o.is_pane_shell) && tokio::time::Instant::now() < until
    {
        tokio::time::sleep(crate::wait::DEFAULT_POLL_INTERVAL).await;
        occupant = read_pane_occupant_within(socket, terminal, Duration::ZERO).await;
    }
    let screen = crate::snapshot::get_screen_scrollback(socket, terminal.clone(), None, true).await;
    let screen = screen
        .as_ref()
        .map_or(ShellCheck::Unanswerable, shell_check);
    let availability = shell_availability(occupant.as_ref(), screen);
    (occupant, availability)
}

/// Read the detector-owned occupant record, allowing its first tick to land.
/// Absence stays distinct from `is_pane_shell: false`.
pub async fn read_pane_occupant(
    socket: &Path,
    terminal: &ResourceId,
) -> Option<PaneOccupantRecord> {
    read_pane_occupant_within(socket, terminal, PANE_OCCUPANT_WAIT).await
}

/// [`read_pane_occupant`] with its own patience: `Duration::ZERO` reads once,
/// for a caller sweeping many panes that cannot wait out each first tick.
pub async fn read_pane_occupant_within(
    socket: &Path,
    terminal: &ResourceId,
    wait: Duration,
) -> Option<PaneOccupantRecord> {
    let mut conn = Connection::connect(socket).await.ok()?;
    let deadline = tokio::time::Instant::now() + wait;
    let mut request_id = 70;
    loop {
        let reply = conn
            .request_metadata(
                request_id,
                Scope::Resource(terminal.clone()),
                RESOURCE_PANE_OCCUPANT_KEY.to_owned(),
            )
            .await
            .ok()?;
        let (answer, _) = reply.into_parts();
        match answer {
            Answer::Ok(Some(bytes)) => {
                drop(conn);
                return parse_pane_occupant(&bytes);
            }
            Answer::Ok(None) => {}
            Answer::Err(_) => {
                drop(conn);
                return None;
            }
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            drop(conn);
            return None;
        }
        tokio::time::sleep(crate::wait::DEFAULT_POLL_INTERVAL.min(remaining)).await;
        request_id += 1;
    }
}

/// The one `phux.agent/v1` state and attention vocabulary, shared with every
/// client through `phux_client_core::agent_record`.
pub use phux_client_core::agent_record::{AgentAttention, AgentState as AgentMetaState};

/// The `phux.agent/v1` record: one agent's declared identity + lifecycle,
/// scoped to the Terminal it runs in.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentRecord {
    /// Human-facing agent name (REQUIRED, non-empty).
    pub name: String,
    /// Open-vocabulary kind slug, e.g. `"claude"`, `"codex"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Declared lifecycle state; absent means unknown.
    #[serde(default)]
    pub state: AgentMetaState,
    /// Declared attention priority; absent derives from `state`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attention: Option<AgentAttention>,
    /// Free-form association label (fleet/job name); the terminal
    /// association is the metadata key's Terminal scope itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
}

impl AgentRecord {
    /// The effective attention: the declared level, or the conventional
    /// derivation from `state` when absent (`blocked` is high, `working`
    /// normal, `done`/`unknown` low, `idle` none).
    #[must_use]
    pub fn effective_attention(&self) -> AgentAttention {
        self.attention
            .unwrap_or_else(|| self.state.default_attention())
    }

    /// Encode this record to the UTF-8 JSON bytes `SET_METADATA` carries.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }
}

pub use phux_client_core::agent_record::MAX_AGENT_RECORD_BYTES;

/// Decode a `phux.agent/v1` value; anything but a JSON object with a
/// non-blank `name` is "no declared agent". The record is read by
/// `phux_client_core::agent_record`, the one reader every client shares.
#[must_use]
pub fn parse_agent_record(bytes: &[u8]) -> Option<AgentRecord> {
    let record = phux_client_core::agent_record::parse_agent_record(bytes)?;
    // An unsupported word already reads as `Normal`.
    Some(AgentRecord {
        name: record.name,
        kind: record.kind,
        state: record.state,
        attention: record.attention.map(|(level, _)| level),
        session: record.session,
    })
}

#[cfg(test)]
mod tests {
    use phux_core::screen::{CellInfo, CellStyle, CursorState};

    use super::*;

    fn cell(row: u16, col: u16, semantic: Option<SemanticContent>) -> CellInfo {
        CellInfo {
            col,
            row,
            semantic,
            style: CellStyle::default(),
        }
    }

    fn cursor_at(y: u16) -> CursorState {
        CursorState {
            x: 2,
            y,
            visible: true,
        }
    }

    fn marked_screen(cursor: Option<CursorState>, cells: Option<Vec<CellInfo>>) -> ScreenState {
        ScreenState {
            pane: 7,
            cols: 80,
            rows: 24,
            cursor,
            lines: vec![String::new(); 24],
            cells,
            ..ScreenState::default()
        }
    }

    #[test]
    fn roundtrips_a_full_record() {
        let record = AgentRecord {
            name: "reviewer".to_owned(),
            kind: Some("claude".to_owned()),
            state: AgentMetaState::Working,
            attention: Some(AgentAttention::Low),
            session: Some("wave1".to_owned()),
        };
        let parsed = parse_agent_record(&record.encode()).expect("roundtrip");
        assert_eq!(parsed, record);
    }

    #[test]
    fn pane_occupant_is_strict_and_privacy_bounded() {
        let record = parse_pane_occupant(br#"{"foreground":"zsh","is_pane_shell":true}"#)
            .expect("valid occupant");
        assert_eq!(record.foreground, "zsh");
        assert!(record.is_pane_shell);

        for malformed in [
            br#"{"foreground":"","is_pane_shell":true}"#.as_slice(),
            br#"{"foreground":"/bin/zsh","is_pane_shell":true}"#.as_slice(),
            br#"{"foreground":"zsh\n","is_pane_shell":true}"#.as_slice(),
            br#"{"foreground":"zsh"}"#.as_slice(),
            br#"["zsh",true]"#.as_slice(),
        ] {
            assert_eq!(parse_pane_occupant(malformed), None, "{malformed:?}");
        }
    }

    #[test]
    fn minimal_record_defaults_state_and_attention() {
        let parsed = parse_agent_record(br#"{"name":"codex"}"#).expect("parse");
        assert_eq!(parsed.name, "codex");
        assert_eq!(parsed.state, AgentMetaState::Unknown);
        assert_eq!(parsed.attention, None);
        assert_eq!(parsed.effective_attention(), AgentAttention::Low);
    }

    #[test]
    fn the_shell_check_reads_the_cursor_row_not_the_whole_screen() {
        let at_prompt = marked_screen(
            Some(cursor_at(10)),
            Some(vec![cell(10, 0, Some(SemanticContent::Prompt))]),
        );
        assert_eq!(shell_check(&at_prompt), ShellCheck::AtPrompt);

        // Same marks, cursor elsewhere: something else has the screen.
        let busy = marked_screen(
            Some(cursor_at(10)),
            Some(vec![cell(3, 0, Some(SemanticContent::Prompt))]),
        );
        assert_eq!(shell_check(&busy), ShellCheck::NotAtPrompt);
    }

    #[test]
    fn server_shell_evidence_fills_only_the_unanswerable_case() {
        let shell = PaneOccupantRecord {
            foreground: "zsh".to_owned(),
            is_pane_shell: true,
            background: false,
            password: false,
            line_mode: false,
            icon: None,
        };
        let busy = PaneOccupantRecord {
            foreground: "vim".to_owned(),
            is_pane_shell: false,
            background: false,
            password: false,
            line_mode: false,
            icon: None,
        };
        assert_eq!(
            shell_availability(Some(&shell), ShellCheck::Unanswerable),
            ShellAvailability::Available
        );
        assert_eq!(
            shell_availability(Some(&shell), ShellCheck::NotAtPrompt),
            ShellAvailability::BusyScreen
        );
        assert_eq!(
            shell_availability(Some(&busy), ShellCheck::AtPrompt),
            ShellAvailability::BusyProcess("vim".to_owned())
        );
        assert_eq!(
            shell_availability(None, ShellCheck::Unanswerable),
            ShellAvailability::Unanswerable
        );
    }

    #[test]
    fn a_screen_without_semantic_marks_is_unanswerable() {
        assert_eq!(
            shell_check(&marked_screen(Some(cursor_at(0)), None)),
            ShellCheck::Unanswerable
        );
        assert_eq!(
            shell_check(&marked_screen(Some(cursor_at(0)), Some(Vec::new()))),
            ShellCheck::Unanswerable
        );
        // Styled cells with no semantic mark carry no prompt evidence either.
        assert_eq!(
            shell_check(&marked_screen(
                Some(cursor_at(0)),
                Some(vec![cell(0, 0, None)])
            )),
            ShellCheck::Unanswerable
        );
        // Marks but no resolvable cursor: the question has no anchor.
        assert_eq!(
            shell_check(&marked_screen(
                None,
                Some(vec![cell(0, 0, Some(SemanticContent::Input))])
            )),
            ShellCheck::Unanswerable
        );
    }
}
