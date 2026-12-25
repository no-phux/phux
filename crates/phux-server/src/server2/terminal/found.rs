//! What the engine finds out about the program in a terminal, as its status.

use phux_resource::creator::{Activity, MAX_STATUS_TEXT_BYTES, Occupant, Status};
use phux_terminal_api::agent_detect::{AgentDetectEvent, AgentReport, DetectedState, PaneOccupant};

/// A program chose these words, and a status takes only one plain line.
pub(super) fn line(text: &str) -> Option<String> {
    let mut line: String = text.chars().filter(|c| !c.is_control()).collect();
    line.truncate(line.floor_char_boundary(MAX_STATUS_TEXT_BYTES));
    (!line.is_empty()).then_some(line)
}

/// Put what was found into `status`, if it says anything of that.
pub(super) fn tell(status: &mut Status, found: AgentDetectEvent) {
    match found {
        AgentDetectEvent::Occupant(found) => {
            // The engine tells of the icon by itself, and not again.
            let icon = status.occupant.take().and_then(|had| had.icon);
            status.occupant = Some(Occupant {
                icon,
                ..occupant(&found)
            });
        }
        AgentDetectEvent::Icon(icon) => {
            status.occupant.get_or_insert_default().icon = icon.as_deref().and_then(line);
        }
        AgentDetectEvent::State(report) => state(status, &report),
        AgentDetectEvent::Reidentified { name, .. } => status.agent = line(&name),
        AgentDetectEvent::Retract => {
            status.agent = None;
            status.activity = Activity::Unknown;
        }
        AgentDetectEvent::AskSentinel(_) | AgentDetectEvent::Ports(_) => {}
    }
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

fn state(status: &mut Status, report: &AgentReport) {
    status.agent = line(&report.name);
    status.activity = match report.state {
        DetectedState::Idle => Activity::Idle,
        DetectedState::Working => Activity::Working,
        DetectedState::Blocked => Activity::NeedsYou,
        DetectedState::Done => Activity::Done,
    };
}
