//! What the engine finds out about the program in a terminal, as its status.

use phux_agent_session::parent::{AgentParent, AgentParentRequest};
use phux_protocol::v2::terminal::{Commands, Detail, Ended, Occupant};
use phux_resource::creator::{Activity, MAX_STATUS_TEXT_BYTES};
use phux_terminal_api::agent_detect::{AgentDetectEvent, AgentReport, DetectedState, PaneOccupant};

/// A program chose these words, and a status takes only one plain line.
pub(super) fn line(text: &str) -> Option<String> {
    let mut line: String = text.chars().filter(|c| !c.is_control()).collect();
    line.truncate(line.floor_char_boundary(MAX_STATUS_TEXT_BYTES));
    (!line.is_empty()).then_some(line)
}

/// One more command is over.
pub(super) fn ended(detail: &mut Detail, last: Ended) -> Commands {
    let over = detail.commands.map_or(0, |had| had.over) + 1;
    *detail.commands.insert(Commands { over, last })
}

/// Put what was found into `detail`, and give what the program does if that
/// says it.
pub(super) fn tell(detail: &mut Detail, found: AgentDetectEvent) -> Option<Activity> {
    match found {
        AgentDetectEvent::Occupant(found) => {
            // These are told of by themselves, and not again.
            let had = detail.occupant.take().unwrap_or_default();
            detail.occupant = Some(Occupant {
                icon: had.icon,
                branch: had.branch,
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
        AgentDetectEvent::AskSentinel(_)
        | AgentDetectEvent::Settled(_)
        | AgentDetectEvent::Ports(_) => {}
    }
    None
}

/// Mark where the output of an agent begins, if one started where there was
/// none or one of another kind, so that it can be read alone.
pub(super) fn mark_start(had: &Detail, now: &Detail, agent: &AgentParent) {
    let is_another = had.agent.is_none() || had.agent_kind != now.agent_kind;
    if now.agent.is_some() && is_another {
        let _ = agent.mailbox.try_send(AgentParentRequest::AgentStarted);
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
        since: found.since,
        command: found.ran.command.as_deref().and_then(line),
        exit: found.ran.exit,
        branch: None,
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
