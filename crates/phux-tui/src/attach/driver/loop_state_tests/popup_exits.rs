// A popup whose exit the server could not queue: the full mailbox owes a
// `JOURNAL_GAP` in its place, and the inventory read after it settles the box.

/// Terminal 2 as a popup that ended with `status`, as `GET_STATE` lists it.
fn ended_popup(status: i32) -> ResourceInfo {
    let mut info = ResourceInfo::new(ResourceId::local(2), WindowId::new(0), 80, 24);
    info.lifecycle = phux_protocol::wire::frame::ResourceLifecycle::Exited;
    info.exit =
        Some(phux_protocol::wire::info::ExitFacet::new(1, 2).with_exit_status(Some(status)));
    info
}

/// The answer to the inventory read `request_id`, listing `resources`.
fn inventory_answer(request_id: u32, resources: Vec<ResourceInfo>) -> FrameKind {
    use phux_protocol::wire::frame::{CommandResult, CommandValue};
    let snapshot = SessionSnapshot::new(SessionId::new(1), WindowId::new(1), ResourceId::local(1))
        .with_resources(resources);
    FrameKind::CommandResult {
        request_id,
        result: CommandResult::OkWith(CommandValue::State(snapshot)),
    }
}

/// The inventory reads among the frames sent since the last look.
async fn inventory_reads(client: &mut Connection, server: &mut Connection) -> Vec<u32> {
    use phux_protocol::wire::frame::{Command, StateScope};
    frames_sent(client, server)
        .await
        .into_iter()
        .filter_map(|frame| match frame {
            FrameKind::Command {
                request_id,
                command:
                    Command::GetState {
                        scope: StateScope::Server,
                    },
            } => Some(request_id),
            _ => None,
        })
        .collect()
}

/// The gap can come before the spawn reply or after it, and while an
/// inventory read that knows nothing of the exit is in flight. A failure is
/// held in every case, and a success closes the box.
#[tokio::test(flavor = "current_thread")]
async fn a_popup_exit_lost_to_a_journal_gap_still_ends_the_box() -> Result<(), AttachError> {
    use phux_protocol::wire::frame::{AgentEvent, SpawnResult};

    let popup = ResourceId::local(2);
    for gap_first in [true, false] {
        for read_in_flight in [true, false] {
            for status in [7, 0] {
                let case = format!("{gap_first} {read_in_flight} {status}");
                let (mut state, mut client, mut server, mut out) =
                    bootstrapped_loop_with(ServerFeatureSet::with(&[])).await;
                let _ = frames_sent(&mut client, &mut server).await;
                state.peers.sweep_pending = false;
                state.mirror.pending_floating.insert(900, "make".to_owned());
                if read_in_flight {
                    state.request_host_inventory(&mut client).await?;
                }
                let reply = FrameKind::ResourceSpawned {
                    request_id: 900,
                    result: SpawnResult::Ok(popup.clone()),
                };
                let gap = FrameKind::Event {
                    terminal: None,
                    event: AgentEvent::JournalGap {
                        first_missing: 3,
                        last_missing: 4,
                    },
                    stamp: None,
                };
                let frames = if gap_first {
                    [gap, reply]
                } else {
                    [reply, gap]
                };
                for frame in frames {
                    state
                        .handle_frame_burst(&mut client, &mut out, None, frame)
                        .await?;
                }
                let slot = &state.mirror.panes[&popup];
                assert!(slot.exited.is_none(), "nothing has said so yet: {case}");

                let mut reads = inventory_reads(&mut client, &mut server).await;
                assert_eq!(reads.len(), 1, "{case}");
                if read_in_flight {
                    // Answered from before the popup ended.
                    let older = inventory_answer(reads[0], Vec::new());
                    state
                        .handle_frame_burst(&mut client, &mut out, None, older)
                        .await?;
                    reads = inventory_reads(&mut client, &mut server).await;
                    assert_eq!(reads.len(), 1, "the gap owes a read of its own: {case}");
                }
                let answer = inventory_answer(reads[0], vec![ended_popup(status)]);
                state
                    .handle_frame_burst(&mut client, &mut out, None, answer)
                    .await?;
                let title = state
                    .mirror
                    .panes
                    .get(&popup)
                    .and_then(|slot| slot.floating.clone());
                let held = (status != 0).then(|| "make · exited 7 · any key".to_owned());
                assert_eq!(title, held, "{case}");
            }
        }
    }
    Ok(())
}
