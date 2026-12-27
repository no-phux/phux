//! Delegated agent credentials through the closed scope matrix (ADR-0163
//! §5, R22, R24): an agent holds `INVENTORY`, `OBSERVE`, `INPUT`, and `BIND`
//! on its own session and nothing else, and a delegation never widens what
//! its launcher holds.

use std::time::Duration;

use jiff::Timestamp;
use phux_core::PrincipalId;
use phux_protocol::kinds::{Requirement, Verb, Verbs, frame_rule};
use phux_protocol::wire::frame::{AttachTarget, Command, InputMode, ReportedAgentState};

use super::{ConnectionGrant, attach, scoped};
use crate::state::ClientId;

/// The connection that launches the agent.
const LAUNCHER: ClientId = ClientId(50);

/// A paired device's connection is a human principal, an automation's is
/// not, and the owner socket is the owner (ADR-0163 §6).
#[test]
fn paired_policy_grants_act_as_the_principal_the_record_was_enrolled_for() {
    use crate::workload::{EnrolledFor, PAIRED_DEVICE_SCOPE};
    use phux_core::actor::PrincipalKind;
    use phux_protocol::policy::TransportType;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workload-keys");
    let enroll = |key: &[u8], scope: &str, enrolled_for: Option<EnrolledFor>| {
        crate::workload::WorkloadRegistry::register_replacing(
            &path,
            key,
            vec![scope.to_owned()],
            None,
            None,
            enrolled_for,
        )
        .unwrap()
        .id
    };
    let phone = enroll(b"phone", "observe,input@host", Some(EnrolledFor::Human));
    let laptop = enroll(b"laptop", PAIRED_DEVICE_SCOPE, Some(EnrolledFor::Human));
    let bot = enroll(b"bot", "*@global", Some(EnrolledFor::Automation));
    let legacy_bot = enroll(b"legacy-bot", "*@global", None);
    let policy = super::paired_policy(&path);
    let kind = |id: &str| {
        policy
            .decide(
                &super::peer(TransportType::Quic),
                Some(&super::credential(id, &[])),
            )
            .unwrap()
            .kind()
    };
    assert_eq!(kind(&phone), PrincipalKind::Human);
    assert_eq!(kind(&laptop), PrincipalKind::Human, "paired by host add");
    assert_eq!(kind(&bot), PrincipalKind::Automation);
    assert_eq!(kind(&legacy_bot), PrincipalKind::Automation);
    assert_eq!(
        policy
            .decide(&super::peer(TransportType::UnixSocket), None)
            .unwrap()
            .kind(),
        PrincipalKind::Human
    );
}
