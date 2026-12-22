//! Resources: extracted from the shared module.
use super::{
    Activation, ActivationId, Arrangement, ArrangementKey, ArrangementOwner, Created, Effect,
    Event, ExecState, ExitPolicy, FreshKeys, Group, LaunchSpec, Out, Outcome, ProcIdentity,
    Refusal, Resource, ResourceKey, Revision, TerminateMode, Tx, check_name, validate_groups,
};
use crate::arrangement::held_open;

// ---- resources -------------------------------------------------------------

/// Last writer wins, as for a session rename.
pub(super) fn resource_rename(
    tx: &mut Tx<'_>,
    key: ResourceKey,
    name: Option<&str>,
) -> Result<Out, Refusal> {
    let current = tx.resource(key).ok_or(Refusal::NotFound)?;
    if let Some(n) = name {
        check_name("name", n)?;
    }
    if current.name.as_deref() == name {
        return Ok(Out::ok(Some(current.revision)));
    }
    let r = tx.resource_mut(key).ok_or(Refusal::NotFound)?;
    r.name = name.map(str::to_owned);
    let revision = r.revision;
    tx.events.push(Event::ResourceRenamed {
        key,
        name: name.map(str::to_owned),
        revision,
    });
    Ok(Out::ok(Some(revision)))
}

/// The resource's activation when its id is `activation`; otherwise
/// [`Refusal::Stale`] naming the current one.
pub(super) fn matching_activation(
    tx: &Tx<'_>,
    resource: ResourceKey,
    activation: ActivationId,
) -> Result<Activation, Refusal> {
    let r = tx.resource(resource).ok_or(Refusal::NotFound)?;
    match &r.activation {
        Some(a) if a.id == activation => Ok(a.clone()),
        other => Err(Refusal::Stale {
            current: other.as_ref().map(|a| a.id),
        }),
    }
}

pub(super) fn resource_terminate(
    tx: &mut Tx<'_>,
    resource: ResourceKey,
    activation: ActivationId,
    mode: TerminateMode,
) -> Result<Out, Refusal> {
    let a = matching_activation(tx, resource, activation)?;
    if let Some(tab) = crate::arrangement::locked_tab_closed_by(tx.org, &lineage(tx.org, resource))
    {
        return Err(locked_refusal(&tab));
    }
    if !(a.state.is_current() || a.state == ExecState::Lost) {
        return Err(Refusal::Stale {
            current: Some(a.id),
        });
    }
    if matches!(a.state, ExecState::Starting | ExecState::Running) {
        tx.set_activation(resource, |a| a.state = ExecState::Stopping);
    }
    tx.effects.push(Effect::Terminate {
        resource,
        activation,
        mode,
        proc: a.host_proc,
    });
    Ok(Out::accepted())
}

/// `resource` and everything bound to it, which closes with it.
fn lineage(org: &crate::org::Org, resource: ResourceKey) -> Vec<ResourceKey> {
    let mut all = vec![resource];
    let mut next = 0;
    while let Some(&parent) = all.get(next) {
        let bound = |r: &&Resource| r.provenance.parent == Some(parent) && !all.contains(&r.key);
        let children: Vec<_> = org.resources().filter(bound).map(|r| r.key).collect();
        all.extend(children);
        next += 1;
    }
    all
}

/// Refuse while `resource`'s activation is current or lost.
pub(super) fn require_inactive(r: &Resource) -> Result<(), Refusal> {
    match r.activation.as_ref().map(|a| a.state) {
        Some(ExecState::Lost) => Err(Refusal::ExecutionUncertain),
        Some(s) if s.is_current() => Err(Refusal::invalid(
            "resource",
            "execution is current; terminate it first",
        )),
        _ => Ok(()),
    }
}

/// No revision check: inactivity is the guard.
pub(super) fn resource_remove(tx: &mut Tx<'_>, key: ResourceKey) -> Result<Out, Refusal> {
    require_inactive(tx.resource(key).ok_or(Refusal::NotFound)?)?;
    if tx.actor.principal != crate::actor::PrincipalId::System
        && let Some(tab) = crate::arrangement::locked_tab_closed_by(tx.org, &[key])
    {
        return Err(locked_refusal(&tab));
    }
    tx.remove_resource(key);
    Ok(Out::ok(None))
}

pub(super) fn resource_relaunch(
    tx: &mut Tx<'_>,
    key: ResourceKey,
    expected: Revision,
    replacement: Option<&LaunchSpec>,
) -> Result<Out, Refusal> {
    let r = tx.checked_resource(key, expected)?;
    require_inactive(r)?;
    let spec = replacement
        .or(r.launch.as_ref())
        .ok_or_else(|| Refusal::invalid("resource", "no launch spec to relaunch"))?;
    super::validate::validate_launch(r.kind, spec)?;
    let spec = spec.clone();
    let id = r
        .activation
        .as_ref()
        .map_or(ActivationId::FIRST, |a| a.id.next());
    let (instance, now) = (tx.org.instance(), tx.now);
    let record = tx.resource_mut(key).ok_or(Refusal::NotFound)?;
    if replacement.is_some() {
        record.launch = Some(spec.clone());
    }
    record.activation = Some(Activation::starting(id, instance, now));
    tx.events.push(Event::ActivationChanged {
        resource: key,
        activation: id,
        state: ExecState::Starting,
        outcome: None,
    });
    tx.effects.push(Effect::Launch {
        resource: key,
        activation: id,
        spec,
    });
    Ok(Out::accepted())
}

pub(super) fn arrangement_replace(
    tx: &mut Tx<'_>,
    fresh: &mut dyn FreshKeys,
    owner: ArrangementOwner,
    expected: Revision,
    groups: &[Group],
    slot_tabs: bool,
) -> Result<Out, Refusal> {
    let ArrangementOwner::Session(session) = owner else {
        return Err(Refusal::Unsupported {
            capability: "workspace".to_owned(),
        });
    };
    let s = tx.session(session).ok_or(Refusal::NotFound)?;
    let existing = s.arrangement;
    let current = existing
        .and_then(|k| tx.arrangement(k))
        .map_or(Revision::ZERO, |a| a.revision);
    if current != expected {
        return Err(Refusal::Conflict { current });
    }
    let carried;
    let groups = if slot_tabs {
        groups
    } else {
        let current = existing.and_then(|k| tx.arrangement(k));
        carried = crate::arrangement::carry_tabs(current.map_or(&[], |a| &a.groups), groups);
        &carried
    };
    // A headless member cannot occupy a leaf or a background slot tab.
    let visible = s.members.iter().filter(|&&key| {
        tx.resource(key)
            .is_some_and(|r| r.kind != crate::ResourceKind::Process)
    });
    validate_groups(groups, visible).map_err(|e| Refusal::invalid("groups", e.to_string()))?;
    let groups = carry_locks(tx.org, existing.and_then(|k| tx.arrangement(k)), groups)?;
    let (key, revision, created) = if let Some(key) = existing {
        let a = tx.arrangement_mut(key).ok_or(Refusal::NotFound)?;
        a.groups = groups;
        (key, a.revision, None)
    } else {
        let key = ArrangementKey::from_bytes(tx.fresh_key(fresh)?);
        tx.arrangements.insert(
            key,
            Some(Arrangement {
                key,
                owner,
                groups,
                revision: Revision::FIRST,
            }),
        );
        tx.session_mut(session)
            .ok_or(Refusal::NotFound)?
            .arrangement = Some(key);
        (key, Revision::FIRST, Some(key))
    };
    tx.events.push(Event::ArrangementChanged {
        key,
        owner,
        revision: Some(revision),
    });
    Ok(Out::created(
        Some(revision),
        Created {
            session: None,
            resource: None,
            arrangement: created,
            entry: None,
        },
    ))
}

/// A replacement's groups with each lock as it stands: a replacement never
/// locks or unlocks (only [`arrangement_lock`] does), so a client that does
/// not know the flag cannot drop it. Refused when it would drop a locked
/// group, or leave it only panes that are already closing.
fn carry_locks(
    org: &crate::org::Org,
    current: Option<&Arrangement>,
    groups: &[Group],
) -> Result<Vec<Group>, Refusal> {
    let locked: Vec<(usize, &Group)> = current.map_or_default(|a| {
        a.groups
            .iter()
            .enumerate()
            .filter(|(_, g)| g.locked)
            .collect()
    });
    let kept = |old: &Group| {
        groups
            .iter()
            .any(|new| new.id == old.id && (held_open(org, new, &[]) || !held_open(org, old, &[])))
    };
    if let Some((index, gone)) = locked.iter().find(|(_, g)| !kept(g)) {
        return Err(locked_refusal(&crate::arrangement::tab_label(gone, *index)));
    }
    Ok(groups
        .iter()
        .map(|g| Group {
            locked: locked.iter().any(|(_, l)| l.id == g.id),
            ..g.clone()
        })
        .collect())
}

/// The refusal a change that would empty a locked tab gets.
pub(super) fn locked_refusal(tab: &str) -> Refusal {
    Refusal::invalid("group", format!("{tab} is locked; unlock it first"))
}

pub(super) fn arrangement_lock(
    tx: &mut Tx<'_>,
    owner: ArrangementOwner,
    group: [u8; 16],
    locked: bool,
) -> Result<Out, Refusal> {
    let ArrangementOwner::Session(session) = owner else {
        return Err(Refusal::Unsupported {
            capability: "workspace".to_owned(),
        });
    };
    let key = tx
        .session(session)
        .ok_or(Refusal::NotFound)?
        .arrangement
        .ok_or(Refusal::NotFound)?;
    let a = tx.arrangement(key).ok_or(Refusal::NotFound)?;
    let current = a
        .groups
        .iter()
        .find(|g| g.id == group)
        .ok_or(Refusal::NotFound)?;
    if current.locked == locked {
        return Ok(Out::ok(Some(a.revision)));
    }
    let a = tx.arrangement_mut(key).ok_or(Refusal::NotFound)?;
    for g in a.groups.iter_mut().filter(|g| g.id == group) {
        g.locked = locked;
    }
    let revision = a.revision;
    tx.events.push(Event::ArrangementChanged {
        key,
        owner,
        revision: Some(revision),
    });
    Ok(Out::ok(Some(revision)))
}

// ---- executor reports ------------------------------------------------------

pub(super) fn resource_launch_reported(
    tx: &mut Tx<'_>,
    resource: ResourceKey,
    activation: ActivationId,
    launch: &LaunchSpec,
) -> Result<Out, Refusal> {
    let current = matching_activation(tx, resource, activation)?;
    if !current.state.is_current() {
        return Err(Refusal::Stale {
            current: Some(current.id),
        });
    }
    let record = tx.resource(resource).ok_or(Refusal::NotFound)?;
    super::validate::validate_launch(record.kind, launch)?;
    if record.launch.as_ref() == Some(launch) {
        return Ok(Out::ok(Some(record.revision)));
    }
    let record = tx.resource_mut(resource).ok_or(Refusal::NotFound)?;
    record.launch = Some(launch.clone());
    Ok(Out::ok(Some(record.revision)))
}

pub(super) fn activation_started(
    tx: &mut Tx<'_>,
    resource: ResourceKey,
    activation: ActivationId,
    proc: Option<ProcIdentity>,
) -> Result<Out, Refusal> {
    let a = matching_activation(tx, resource, activation)?;
    if a.state != ExecState::Starting {
        return Err(Refusal::Stale {
            current: Some(a.id),
        });
    }
    let revision = tx.set_activation(resource, |a| {
        a.state = ExecState::Running;
        a.host_proc = proc;
    });
    Ok(Out::ok(revision))
}

/// An observed completion of a [`ExitPolicy::Remove`] resource removes the
/// record in the same transition. An unobserved one (a crash) keeps it.
pub(super) fn activation_ended(
    tx: &mut Tx<'_>,
    resource: ResourceKey,
    activation: ActivationId,
    state: ExecState,
    outcome: Outcome,
    diagnostic: Option<crate::LaunchDiagnostic>,
) -> Result<Out, Refusal> {
    if !matches!(state, ExecState::Completed | ExecState::Failed) {
        return Err(Refusal::invalid(
            "state",
            "an ending is completed or failed",
        ));
    }
    let a = matching_activation(tx, resource, activation)?;
    if !(a.state.is_current() || a.state == ExecState::Lost) {
        return Err(Refusal::Stale {
            current: Some(a.id),
        });
    }
    let now = tx.now;
    let revision = tx.set_activation(resource, |a| {
        a.state = state;
        a.ended = Some(now);
        a.outcome = Some(outcome);
        a.diagnostic = diagnostic;
    });
    let remove = state == ExecState::Completed
        && outcome.is_observed()
        && tx
            .resource(resource)
            .is_some_and(|r| r.on_exit == ExitPolicy::Remove);
    if remove {
        tx.remove_resource(resource);
        return Ok(Out::ok(None));
    }
    forget_exited_program(tx, resource, outcome);
    Ok(Out::ok(revision))
}

/// Clear a normally exited program's resume token in the same durable
/// transition as its exit. An engine's separate token drain may run after
/// completion, when launch reports are already stale. Signals and unknown
/// ends keep the token for recovery.
fn forget_exited_program(tx: &mut Tx<'_>, resource: ResourceKey, outcome: Outcome) {
    if !matches!(
        outcome,
        Outcome::Exit(crate::process::ExitOutcome {
            status: Some(_),
            ..
        })
    ) {
        return;
    }
    if let Some(LaunchSpec::Terminal(launch)) =
        tx.resource_mut(resource).and_then(|r| r.launch.as_mut())
    {
        launch.resume = None;
    }
}

pub(super) fn activation_lost(
    tx: &mut Tx<'_>,
    resource: ResourceKey,
    activation: ActivationId,
) -> Result<Out, Refusal> {
    let a = matching_activation(tx, resource, activation)?;
    if !a.state.is_current() {
        return Err(Refusal::Stale {
            current: Some(a.id),
        });
    }
    let revision = tx.set_activation(resource, |a| a.state = ExecState::Lost);
    Ok(Out::ok(revision))
}
