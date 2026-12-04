//! Delegated agent credentials through the closed scope matrix (ADR-0163
//! §5, R22, R24): an agent holds `INVENTORY`, `OBSERVE`, `INPUT`, and `BIND`
//! on its own session and nothing else, and a delegation never widens what
//! its launcher holds.

use std::time::Duration;

use jiff::Timestamp;
use phux_core::PrincipalId;
use phux_protocol::kinds::{Requirement, Verb, Verbs, frame_rule};
use phux_protocol::wire::frame::{AttachTarget, Command, InputMode, ReportedAgentState};

use super::{ConnectionGrant, World, admits, admits_command, attach, samples, scoped, world};
use crate::delegation::{AGENT_VERBS, DelegatedCredential, DelegationError, DelegationRequest};
use crate::state::ClientId;

/// The connection that launches the agent.
const LAUNCHER: ClientId = ClientId(50);

/// Mint, as `launcher_grant`, a delegation on `alpha`.
fn delegate(
    world: &mut World,
    launcher_grant: ConnectionGrant,
    request: DelegationRequest,
) -> Result<DelegatedCredential, DelegationError> {
    world.state.set_connection_grant(LAUNCHER, launcher_grant);
    world
        .state
        .mint_delegation(LAUNCHER, world.alpha_session, request, Timestamp::now())
}

/// The grant an agent the owner launched on `alpha` connects with.
fn agent(world: &mut World) -> ConnectionGrant {
    let credential = delegate(
        world,
        ConnectionGrant::owner(),
        DelegationRequest::default(),
    )
    .expect("the owner may delegate the agent default");
    world
        .state
        .delegated_grant(&credential.id, Timestamp::now())
        .expect("a fresh credential admits")
}

fn request(verbs: &[Verb]) -> DelegationRequest {
    DelegationRequest {
        verbs: Verbs::of(verbs),
        ..DelegationRequest::default()
    }
}

#[test]
fn a_delegated_agent_is_a_credential_acting_for_the_owner() {
    let mut world = world();
    let credential = delegate(
        &mut world,
        ConnectionGrant::owner(),
        DelegationRequest::default(),
    )
    .unwrap();
    assert_eq!(credential.verbs, AGENT_VERBS);
    assert_eq!(credential.on_behalf_of, PrincipalId::Owner);
    let grant = world
        .state
        .delegated_grant(&credential.id, Timestamp::now())
        .unwrap();
    assert_eq!(grant.principal(), &credential.principal());
    assert_eq!(grant.kind(), phux_core::actor::PrincipalKind::Agent);
    assert_eq!(grant.on_behalf_of(), Some(&PrincipalId::Owner));
    assert!(grant.expires_at.is_some_and(|at| at > Timestamp::now()));
}

/// Every row the agent's grant admits needs only agent verbs; in
/// particular no `SIGNAL`, `TERMINATE`, `ORGANIZE`, or `CREATE`.
#[test]
fn a_delegated_agent_is_admitted_only_rows_needing_agent_verbs() {
    let mut world = world();
    let grant = agent(&mut world);
    let mut admitted = 0;
    for frame in &samples(&mut world) {
        if !admits(&world, &grant, frame) {
            continue;
        }
        admitted += 1;
        if let Requirement::Verbs(verbs) = frame_rule(frame).requirement {
            assert_eq!(
                verbs.bits() & !AGENT_VERBS.bits(),
                0,
                "`{}` admitted with {verbs:?}: {frame:?}",
                frame_rule(frame).case
            );
        }
    }
    assert!(admitted > 0, "the agent can still observe and type");
}

/// An agent may type into its own session's panes but holds no `INPUT` on
/// the server, so it opens no forward and gets no provider credential, even
/// for an agent session under a pane it can type into.
#[test]
fn a_delegated_agent_gets_no_provider_endpoint() {
    let mut world = world();
    let grant = agent(&mut world);
    let child = super::agent_child(&mut world);
    let alpha = world.alpha.clone();
    assert!(admits_command(
        &world,
        &grant,
        Command::RouteInput {
            terminal_id: alpha,
            event: phux_protocol::input::InputEvent::Focus(
                phux_protocol::input::focus::FocusEvent::Gained
            ),
        }
    ));
    assert!(!admits_command(
        &world,
        &grant,
        Command::AgentSessionEndpoint {
            agent_session_id: child,
        }
    ));
}

/// `BIND` on its own session (R24): the agent attaches, asks for the input
/// lease, and reports its agent state there, and nowhere else.
#[test]
fn a_delegated_agent_binds_attaches_and_reports_only_in_its_session() {
    let mut world = world();
    let grant = agent(&mut world);
    let (alpha, beta) = (world.alpha.clone(), world.beta.clone());
    assert!(admits(
        &world,
        &grant,
        &attach(AttachTarget::ByName("alpha".to_owned()))
    ));
    assert!(!admits(
        &world,
        &grant,
        &attach(AttachTarget::ByName("beta".to_owned()))
    ));
    let lease = |terminal_id| Command::AcquireInput {
        terminal_id,
        mode: InputMode::Cooperative,
        ttl_ms: 0,
    };
    let report = |terminal_id| Command::ReportAgentState {
        terminal_id,
        state: ReportedAgentState::Working,
    };
    assert!(admits_command(&world, &grant, lease(alpha.clone())));
    assert!(admits_command(&world, &grant, report(alpha)));
    assert!(!admits_command(&world, &grant, lease(beta.clone())));
    assert!(!admits_command(&world, &grant, report(beta)));
}

#[test]
fn delegation_refuses_every_verb_outside_the_agent_set() {
    for verb in [Verb::Create, Verb::Signal, Verb::Organize, Verb::Terminate] {
        let mut world = world();
        assert_eq!(
            delegate(
                &mut world,
                ConnectionGrant::owner(),
                request(&[Verb::Observe, verb])
            ),
            Err(DelegationError::Widens(verb)),
            "{verb:?}"
        );
    }
}

#[test]
fn delegation_never_widens_the_launchers_grant() {
    let mut world = world();
    let g = world.alpha_group;
    // The launcher may observe its session but not bind to or type into it.
    let observer = scoped(&[&format!("inventory,observe@group:{g}")]);
    assert_eq!(
        delegate(&mut world, observer.clone(), DelegationRequest::default()),
        Err(DelegationError::LauncherLacks(Verb::Bind))
    );
    // Narrowing to what it holds succeeds.
    let narrowed = delegate(&mut world, observer, request(&[Verb::Observe])).unwrap();
    assert_eq!(narrowed.verbs, Verbs::of(&[Verb::Observe]));

    // Every verb on another session is not every verb on this one.
    let elsewhere = scoped(&[&format!(
        "inventory,observe,input@group:{}",
        world.state.idspace.intern_session(world.beta_session).get()
    )]);
    assert_eq!(
        delegate(&mut world, elsewhere, DelegationRequest::default()),
        Err(DelegationError::LauncherLacks(Verb::Inventory))
    );
    // One Terminal of the session is not the whole session.
    let one_terminal = scoped(&[&format!(
        "inventory,observe,input@terminal:{}",
        super::local_id(&world.alpha)
    )]);
    assert_eq!(
        delegate(&mut world, one_terminal, DelegationRequest::default()),
        Err(DelegationError::LauncherLacks(Verb::Inventory))
    );
}

#[test]
fn a_delegate_redelegating_keeps_its_human_and_cannot_outlive_itself() {
    let mut world = world();
    let parent = agent(&mut world);
    let parent_expiry = parent.expires_at.unwrap();
    let child = delegate(
        &mut world,
        parent.clone(),
        DelegationRequest {
            verbs: Verbs::of(&[Verb::Observe]),
            lifetime: Duration::from_hours(30 * 24),
        },
    )
    .unwrap();
    assert_eq!(child.on_behalf_of, PrincipalId::Owner);
    assert_eq!(&child.delegator, parent.principal());
    assert!(child.expires_at <= parent_expiry);
}

#[test]
fn a_lifetime_is_clamped_and_a_lapsed_launcher_mints_nothing() {
    let mut world = world();
    let long = delegate(
        &mut world,
        ConnectionGrant::owner(),
        DelegationRequest {
            lifetime: Duration::from_hours(365 * 24),
            ..DelegationRequest::default()
        },
    )
    .unwrap();
    assert!(
        long.expires_at
            <= Timestamp::now()
                + jiff::SignedDuration::try_from(crate::delegation::MAX_LIFETIME).unwrap()
    );
    let mut lapsed = scoped(&["*@global"]);
    lapsed.expires_at = Some(Timestamp::now() - jiff::SignedDuration::from_secs(1));
    assert_eq!(
        delegate(&mut world, lapsed, DelegationRequest::default()),
        Err(DelegationError::NoLauncherGrant)
    );
}

#[test]
fn a_withdrawn_or_expired_credential_admits_nothing() {
    let mut world = world();
    let credential = delegate(
        &mut world,
        ConnectionGrant::owner(),
        DelegationRequest::default(),
    )
    .unwrap();
    let later = credential.expires_at + jiff::SignedDuration::from_secs(1);
    assert!(world.state.delegated_grant(&credential.id, later).is_none());

    world.state.set_connection_grant(
        ClientId(60),
        world
            .state
            .delegated_grant(&credential.id, Timestamp::now())
            .unwrap(),
    );
    assert_eq!(
        world.state.withdraw_delegation(&credential.id),
        vec![ClientId(60)],
        "withdrawal names the live connections to revoke"
    );
    assert!(
        world
            .state
            .delegated_grant(&credential.id, Timestamp::now())
            .is_none()
    );
}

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
