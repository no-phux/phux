//! Server-held approvals against a real server: a `?signal`
//! workload's kill is held, the owner's runtime lists it, approves it once,
//! and a second decision on the same id comes back stale, not retried.

use super::*;

use phux_client_runtime::approvals::{Decision, DecisionOutcome};
use phux_client_runtime::session::{Session, control_caps};
use phux_protocol::ids::ApprovalId;
use phux_protocol::wire::frame::{Command, CommandResult};

async fn decision_outcome(client: &Client, id: ApprovalId) -> DecisionOutcome {
    wait_for_event(client, "the decision's outcome", |event| match event {
        Event::ApprovalDecision {
            id: decided,
            outcome,
            ..
        } if *decided == id => Some(outcome.clone()),
        _ => None,
    })
    .await
}

#[test]
fn a_held_kill_is_listed_approved_once_and_a_second_decision_is_stale() {
    run_local(async {
        let server = OldServer::setup().listen().start().unwrap();
        let owner = Runtime::connect(Target::uds(&server.socket), options()).unwrap();
        wait_for_status(&owner, Status::Attached).await;
        owner.with_control(phux_client_runtime::control::ControlPlane::watch_approvals);
        let victim = spawn_cat(&owner).await;
        assert!(owner.approvals_supported());
        assert!(owner.approvals().is_empty());

        let target = device::quic(&server, &["observe,bind,?signal@global"]);
        let mut requester =
            Session::connect_target(&target, "held-requester".to_owned(), control_caps())
                .await
                .unwrap();
        requester
            .send(&FrameKind::Command {
                request_id: 7,
                command: Command::KillResource {
                    terminal_id: victim.clone(),
                    operation_id: None,
                },
            })
            .await
            .unwrap();

        wait_for_event(&owner, "the held kill listed", |event| {
            matches!(event, Event::ApprovalsChanged).then_some(())
        })
        .await;
        let listed = owner.approvals();
        assert_eq!(listed.len(), 1, "{listed:?}");
        assert_eq!(listed[0].method, "KILL_RESOURCE");
        assert_eq!(
            listed[0].requester.client_name.as_deref(),
            Some("held-requester")
        );
        let id = ApprovalId::parse(&listed[0].id).unwrap();

        assert!(owner.with_control(|control| control.decide_approval(id, Decision::Approve)));
        assert_eq!(decision_outcome(&owner, id).await, DecisionOutcome::Decided);
        assert!(owner.approvals().is_empty());
        let result = tokio::time::timeout(DEADLINE, async {
            loop {
                if let FrameKind::CommandResult {
                    request_id: 7,
                    result,
                } = requester.recv().await.unwrap()
                {
                    return result;
                }
            }
        })
        .await
        .expect("the approved kill answers its requester");
        assert!(
            !matches!(result, CommandResult::Error { .. }),
            "the approved kill ran: {result:?}"
        );

        assert!(owner.with_control(|control| control.decide_approval(id, Decision::Deny)));
        assert_eq!(
            decision_outcome(&owner, id).await,
            DecisionOutcome::Stale,
            "a second decision on a decided approval is stale"
        );
        assert!(owner.approvals().is_empty());

        requester.shutdown().await;
        owner.close();
        server.stop().await.unwrap();
    })
    .unwrap();
}
