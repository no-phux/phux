use std::path::{Path, PathBuf};
use std::time::Duration;

use phux_client::agent_meta::{AgentMetaState, AgentRecord};
use phux_client::attach::AttachError;
use phux_client::attach::connection::{Answer, Connection};
use phux_config::socket::default_socket_path;
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::info::SessionSnapshot;

use super::Counts;

const DEADLINE: Duration = Duration::from_secs(5);

pub(super) fn collect(socket: Option<PathBuf>) -> Result<(Counts, bool), String> {
    let socket = socket.unwrap_or_else(default_socket_path);
    let rt = crate::commands::build_cli_runtime().map_err(|err| err.to_string())?;
    rt.block_on(async {
        tokio::time::timeout(DEADLINE, read_local(&socket))
            .await
            .map_err(|_| format!("local fleet query timed out after {}s", DEADLINE.as_secs()))?
            .map_err(|err| err.to_string())
    })
}

async fn read_local(socket: &Path) -> Result<(Counts, bool), AttachError> {
    let mut conn = Connection::connect(socket).await?;
    let view = phux_client::state::get_state_on(&mut conn).await?;
    let panes = local_terminals(view.snapshot());
    if panes.is_empty() {
        return Ok((Counts::default(), !view.is_complete()));
    }
    // GET_STATE used request 0. The batch returns one answer per terminal.
    let (answers, degradation) =
        phux_client::agent_record::get_records(&mut conn, &panes, 1).await?;
    Ok(tally(
        answers,
        !view.is_complete() || !degradation.is_complete(),
    ))
}

// GET_STATE only supports Server scope. A hub may include satellites;
// exclude those before requesting metadata so each host counts its own.
fn local_terminals(snapshot: &SessionSnapshot) -> Vec<&ResourceId> {
    phux_client::resource::terminals(snapshot)
        .map(|pane| &pane.id)
        .filter(|id| id.is_local())
        .collect()
}

fn tally(answers: Vec<Answer<Option<AgentRecord>>>, mut partial: bool) -> (Counts, bool) {
    let mut counts = Counts::default();
    for answer in answers {
        partial |= answer.is_err();
        match answer.ok().flatten().map(|record| record.state) {
            Some(AgentMetaState::Working) => counts.working += 1,
            Some(AgentMetaState::Blocked) => counts.blocked += 1,
            Some(AgentMetaState::Idle) => counts.idle += 1,
            Some(AgentMetaState::Done) => counts.done += 1,
            Some(AgentMetaState::Unknown) | None => counts.unknown += 1,
        }
    }
    (counts, partial)
}

#[cfg(test)]
mod tests {
    use super::*;
    use phux_client::attach::connection::Refusal;
    use phux_protocol::wire::frame::ErrorCode;

    #[test]
    fn excludes_satellites_and_agent_session_children() {
        use phux_protocol::ids::{ResourceKind, SatelliteHost, SessionId, WindowId};
        use phux_protocol::wire::info::ResourceInfo;

        let window = WindowId::new(1);
        let local = ResourceId::local(7);
        let remote = ResourceId::satellite(SatelliteHost::new("edge"), 7);
        let snapshot = SessionSnapshot::new(SessionId::new(1), window, local.clone())
            .with_resources(vec![
                ResourceInfo::new(local.clone(), window, 80, 24),
                ResourceInfo::new(remote, window, 80, 24),
                ResourceInfo::new(ResourceId::local(8), window, 0, 0)
                    .with_kind(ResourceKind::AgentSession)
                    .with_parent(Some(local.clone())),
            ]);
        assert_eq!(local_terminals(&snapshot), [&local]);
    }

    #[test]
    fn every_terminal_counts_even_without_a_record() {
        use AgentMetaState::{Blocked, Done, Idle, Unknown, Working};
        let mut answers: Vec<_> = [Working, Blocked, Idle, Done, Unknown, Working]
            .into_iter()
            .map(|state| {
                Ok(Some(AgentRecord {
                    state,
                    ..AgentRecord::default()
                }))
            })
            .collect();
        answers.push(Ok(None));
        let (counts, partial) = tally(answers, false);
        assert!(!partial);
        assert_eq!((counts.working, counts.blocked, counts.idle), (2, 1, 1));
        assert_eq!((counts.done, counts.unknown), (1, 2));
    }

    #[test]
    fn refusal_counts_as_unknown_and_notices_survive_success() {
        let refused = Refusal {
            code: ErrorCode::PermissionDenied,
            message: "read failed".into(),
        };
        let (counts, partial) = tally(vec![Err(refused)], false);
        assert!(partial);
        assert_eq!(counts.unknown, 1);
        assert!(tally(vec![Ok(None)], true).1);
    }
}
