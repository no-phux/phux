//! What the engine finds out about the program in a terminal, as its status.

use phux_protocol::v2::terminal::{Detail, Occupant};
use phux_resource::creator::{Activity, MAX_STATUS_TEXT_BYTES};
use phux_terminal_api::agent_detect::{AgentDetectEvent, AgentReport, DetectedState, PaneOccupant};

/// A program chose these words, and a status takes only one plain line.
pub(super) fn line(text: &str) -> Option<String> {
    let mut line: String = text.chars().filter(|c| !c.is_control()).collect();
    line.truncate(line.floor_char_boundary(MAX_STATUS_TEXT_BYTES));
    (!line.is_empty()).then_some(line)
}

/// Put what was found into `detail`, and give what the program does if that
/// says it.
pub(super) fn tell(detail: &mut Detail, found: AgentDetectEvent) -> Option<Activity> {
    match found {
        AgentDetectEvent::Occupant(found) => {
            // The engine tells of the icon by itself, and not again.
            let icon = detail.occupant.take().and_then(|had| had.icon);
            detail.occupant = Some(Occupant {
                icon,
                ..occupant(&found)
            });
        }
        AgentDetectEvent::Icon(icon) => {
            detail.occupant.get_or_insert_default().icon = icon.as_deref().and_then(line);
        }
        AgentDetectEvent::State(report) => {
            (detail.agent, detail.agent_kind) = (line(&report.name), line(&report.kind));
            return Some(activity(&report));
        }
        AgentDetectEvent::Reidentified { kind, name } => {
            (detail.agent, detail.agent_kind) = (line(&name), line(&kind));
        }
        AgentDetectEvent::Retract => {
            (detail.agent, detail.agent_kind) = (None, None);
            return Some(Activity::Unknown);
        }
        // `Settled` is for the branch of its folder, which no status says yet.
        AgentDetectEvent::AskSentinel(_)
        | AgentDetectEvent::Ports(_)
        | AgentDetectEvent::Settled(_) => {}
    }
    None
}

fn occupant(found: &PaneOccupant) -> Occupant {
    Occupant {
        foreground: line(&found.foreground).unwrap_or_default(),
        is_pane_shell: found.is_pane_shell,
        background: found.background,
        password: found.password,
        line_mode: found.line_mode,
        icon: None,
        script: found.script.as_deref().and_then(line),
    }
}

const fn activity(report: &AgentReport) -> Activity {
    match report.state {
        DetectedState::Idle => Activity::Idle,
        DetectedState::Working => Activity::Working,
        DetectedState::Blocked => Activity::NeedsYou,
        DetectedState::Done => Activity::Done,
    }
}
