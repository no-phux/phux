//! Placement: extracted from the shared module.
use super::{
    ActivationId, ArrangementKey, ArrangementOwner, BTreeMap, BTreeSet, CreatePlacement, Created,
    Event, ExitPolicy, FreshKeys, Group, HashSet, InverseEdit, MAX_MOVE_BATCH, NewResource,
    OperationId, Out, RecordRef, Refusal, ResourceKey, Revision, RevisionPin, SessionKey,
    SourcePin, Tx, Undo, arrangement_replace, first_group, resources::locked_refusal, set_intake,
};
use crate::arrangement::EntryRef;

// ---- membership ------------------------------------------------------------

pub(super) fn resource_create(
    tx: &mut Tx<'_>,
    fresh: &mut dyn FreshKeys,
    session: Option<SessionKey>,
    spec: &NewResource,
    placement: Option<&CreatePlacement>,
) -> Result<Out, Refusal> {
    let session = session.unwrap_or_else(|| tx.org.authority().intake_session());
    if tx.session(session).is_none() {
        return Err(Refusal::NotFound);
    }
    if placement.is_some() && spec.kind == crate::ResourceKind::Process {
        return Err(Refusal::invalid("placement", "a process has no pane"));
    }
    let key = tx.create_resource(fresh, session, spec)?;
    if placement.is_some() && spec.on_exit == ExitPolicy::Retain {
        tx.resource_mut(key)
            .ok_or(Refusal::NotFound)?
            .durable_result = true;
    }
    let placed = placement
        .map(|placement| place_created_resource(tx, fresh, session, key, placement))
        .transpose()?;
    Ok(Out::created(
        Some(Revision::FIRST),
        Created {
            session: None,
            resource: Some(key),
            arrangement: placed.map(|(arrangement, _)| arrangement),
            entry: placed.map(|(_, entry)| entry),
        },
    ))
}

/// Commit a placement in the same transition as its resource and launch intent.
pub(super) fn place_created_resource(
    tx: &mut Tx<'_>,
    fresh: &mut dyn FreshKeys,
    session: SessionKey,
    resource: ResourceKey,
    placement: &CreatePlacement,
) -> Result<(ArrangementKey, [u8; 16]), Refusal> {
    use crate::arrangement::LayoutNode;
    let key = tx
        .session(session)
        .and_then(|s| s.arrangement)
        .ok_or(Refusal::NotFound)?;
    let arrangement = tx.arrangement(key).ok_or(Refusal::NotFound)?;
    let revision = arrangement.revision;
    let mut groups = arrangement.groups.clone();
    let entry = EntryRef::member(tx.fresh_key(fresh)?, resource);
    match placement {
        CreatePlacement::NewGroup => groups.push(Group {
            locked: false,
            id: tx.fresh_key(fresh)?,
            name: None,
            tree: LayoutNode::Leaf(entry.clone()),
        }),
        CreatePlacement::Beside {
            entry: anchor,
            resource: target,
            instance,
            activation,
            dir,
            ratio,
        } => {
            validate_placement_target(tx, session, *target, *instance, *activation)?;
            split_created_entry(&mut groups, *anchor, *target, entry.clone(), *dir, *ratio)?;
        }
    }
    arrangement_replace(
        tx,
        fresh,
        ArrangementOwner::Session(session),
        revision,
        &groups,
        true,
    )?;
    Ok((key, entry.entry))
}

/// Split the slot that holds the `anchor` entry, in front or behind another,
/// and put `entry` in the new half.
pub(super) fn split_created_entry(
    groups: &mut [Group],
    anchor: [u8; 16],
    target: ResourceKey,
    entry: EntryRef,
    dir: crate::arrangement::SplitDir,
    ratio: f32,
) -> Result<(), Refusal> {
    let (group, slot) = groups
        .iter_mut()
        .find_map(|group| {
            let holds = |leaf: &&&EntryRef| leaf.slot_entries().any(|e| e.entry == anchor);
            let slot = group.tree.leaves().iter().find(holds).copied().cloned()?;
            Some((group, slot))
        })
        .ok_or(Refusal::NotFound)?;
    let anchor = slot
        .slot_entries()
        .find(|entry| entry.entry == anchor)
        .ok_or(Refusal::NotFound)?;
    if anchor.resource() != Some(target) {
        return Err(Refusal::invalid(
            "placement",
            "entry no longer shows the observed resource",
        ));
    }
    group
        .tree
        .split(&slot, entry, dir, ratio)
        .map_err(|error| Refusal::invalid("placement", error.to_string()))
}

pub(super) fn validate_placement_target(
    tx: &Tx<'_>,
    session: SessionKey,
    resource: ResourceKey,
    instance: crate::keys::InstanceId,
    activation: ActivationId,
) -> Result<(), Refusal> {
    let record = tx.resource(resource).ok_or(Refusal::NotFound)?;
    if record.session != session {
        return Err(Refusal::invalid(
            "placement",
            "anchor is not a member of the destination session",
        ));
    }
    let current = record
        .activation
        .as_ref()
        .ok_or(Refusal::Stale { current: None })?;
    if current.instance != instance || current.id != activation || !current.state.is_current() {
        return Err(Refusal::Stale {
            current: Some(current.id),
        });
    }
    Ok(())
}

/// One resource on its way to a session.
struct Moving {
    resource: ResourceKey,
    to: SessionKey,
    /// The named resource that takes this one along, for one no caller named.
    with: Option<ResourceKey>,
}

/// `moves` and nothing else.
fn exactly(moves: &[(ResourceKey, SessionKey)]) -> Vec<Moving> {
    let named = |&(resource, to): &(ResourceKey, SessionKey)| Moving {
        resource,
        to,
        with: None,
    };
    moves.iter().map(named).collect()
}

/// `moves`, each followed by what is bound to the moved resource and shares
/// its session. A bound resource that `moves` names itself goes only where
/// it says.
fn with_bound(tx: &Tx<'_>, moves: &[(ResourceKey, SessionKey)]) -> Vec<Moving> {
    let session = |key: ResourceKey| tx.resource(key).map(|r| r.session);
    let sources: BTreeSet<SessionKey> = moves
        .iter()
        .filter_map(|(resource, _)| session(*resource))
        .collect();
    let mut bound: BTreeMap<ResourceKey, Vec<ResourceKey>> = BTreeMap::new();
    for member in sources
        .iter()
        .filter_map(|session| tx.session(*session))
        .flat_map(|session| &session.members)
    {
        if let Some(parent) = tx.resource(*member).and_then(|r| r.provenance.parent) {
            bound.entry(parent).or_default().push(*member);
        }
    }
    let mut seen: HashSet<ResourceKey> = moves.iter().map(|(resource, _)| *resource).collect();
    let mut all = Vec::with_capacity(moves.len());
    for &(named, to) in moves {
        let from = session(named);
        let mut next = all.len();
        all.push(Moving {
            resource: named,
            to,
            with: None,
        });
        while from != Some(to)
            && let Some(parent) = all.get(next).map(|moving| moving.resource)
        {
            let children = bound.get(&parent).into_iter().flatten().copied();
            let along = children.filter(|child| session(*child) == from && seen.insert(*child));
            all.extend(along.map(|resource| Moving {
                resource,
                to,
                with: Some(named),
            }));
            next += 1;
        }
    }
    all
}

/// Make `moves` and build the undo that puts each back where it was,
/// including the source arrangement a move prunes. Refused when it would
/// empty a locked tab.
///
/// The caller places what it named. What came along was not named, so
/// whatever of it had a place gets a tab in the destination here, one for
/// each resource it came with.
fn move_with_undo(
    tx: &mut Tx<'_>,
    fresh: &mut dyn FreshKeys,
    moves: Vec<Moving>,
) -> Result<Option<Undo>, Refusal> {
    let mut inverse = Vec::new();
    let mut layouts = Vec::new();
    let mut touched = Vec::new();
    let leaving: Vec<ResourceKey> = moves
        .iter()
        .filter(|m| tx.resource(m.resource).is_some_and(|r| r.session != m.to))
        .map(|m| m.resource)
        .collect();
    if let Some(tab) = crate::arrangement::locked_tab_closed_by(tx.org, &leaving) {
        return Err(locked_refusal(&tab));
    }
    let mut shown: BTreeMap<(SessionKey, ResourceKey), Vec<ResourceKey>> = BTreeMap::new();
    for Moving { resource, to, with } in moves {
        let record = tx.resource(resource).ok_or(Refusal::NotFound)?;
        let (from, parent) = (record.session, record.provenance.parent);
        if from == to {
            continue;
        }
        if let Some(a) = tx
            .session(from)
            .and_then(|s| s.arrangement)
            .and_then(|key| tx.arrangement(key))
            .filter(|a| a.resources().contains(&resource))
        {
            if !layouts
                .iter()
                .any(|e| matches!(e, InverseEdit::Arrangement { key, .. } if *key == a.key))
            {
                touched.push(RecordRef::Arrangement(a.key));
                layouts.push(InverseEdit::Arrangement {
                    key: a.key,
                    groups: a.groups.clone(),
                });
            }
            if let Some(named) = with {
                shown.entry((to, named)).or_default().push(resource);
            }
        }
        if tx.move_resource(resource, to)? != to {
            inverse.push(InverseEdit::Membership { resource, to: from });
            // One that moves with its parent is held to being beside it
            // still, not to its revision ([`require_beside_parent`]).
            let beside = parent.is_some_and(|parent| leaving.contains(&parent));
            touched.extend((!beside).then_some(RecordRef::Resource(resource)));
            touched.extend([RecordRef::Session(from), RecordRef::Session(to)]);
        }
    }
    for ((session, _), resources) in shown {
        place_in_new_tab(tx, fresh, session, &resources)?;
    }
    inverse.extend(layouts);
    Ok((!inverse.is_empty()).then(|| Undo {
        inverse,
        pins: tx.pins(touched),
    }))
}

/// Add a tab to `session` that shows `resources`.
fn place_in_new_tab(
    tx: &mut Tx<'_>,
    fresh: &mut dyn FreshKeys,
    session: SessionKey,
    resources: &[ResourceKey],
) -> Result<(), Refusal> {
    let current = tx
        .session(session)
        .and_then(|s| s.arrangement)
        .and_then(|key| tx.arrangement(key));
    let (revision, mut groups) = current.map_or((Revision::ZERO, Vec::new()), |a| {
        (a.revision, a.groups.clone())
    });
    groups.extend(first_group(resources, fresh));
    let owner = ArrangementOwner::Session(session);
    arrangement_replace(tx, fresh, owner, revision, &groups, true).map(drop)
}

/// An undo that moves `resource` back without pinning its revision: it moved
/// with its parent and must still be in the same session.
fn require_beside_parent(tx: &Tx<'_>, resource: ResourceKey) -> Result<(), Refusal> {
    let record = tx.resource(resource).ok_or(Refusal::Conflict {
        current: Revision::ZERO,
    })?;
    let parent = record.provenance.parent.and_then(|p| tx.resource(p));
    if parent.is_some_and(|parent| parent.session == record.session) {
        return Ok(());
    }
    Err(Refusal::Conflict {
        current: record.revision,
    })
}

pub(super) fn resource_move(
    tx: &mut Tx<'_>,
    fresh: &mut dyn FreshKeys,
    resource: ResourceKey,
    (from, from_expected): (SessionKey, Revision),
    (to, to_expected): (SessionKey, Revision),
) -> Result<Out, Refusal> {
    let current = tx.resource(resource).ok_or(Refusal::NotFound)?;
    if current.session != from {
        return Err(Refusal::Conflict {
            current: current.revision,
        });
    }
    tx.checked_session(from, from_expected)?;
    tx.checked_session(to, to_expected)?;
    let undo = move_with_undo(tx, fresh, with_bound(tx, &[(resource, to)]))?;
    let revision = tx.resource(resource).map(|r| r.revision);
    let out = Out::ok(revision);
    Ok(match undo {
        Some(u) => out.with_undo(u),
        None => out,
    })
}

pub(super) fn resource_move_many(
    tx: &mut Tx<'_>,
    fresh: &mut dyn FreshKeys,
    resources: &[ResourceKey],
    sources: &[SourcePin],
    to: SessionKey,
    to_expected: Revision,
) -> Result<Out, Refusal> {
    if resources.is_empty() {
        return Err(Refusal::invalid("resources", "empty selection"));
    }
    if resources.len() > MAX_MOVE_BATCH {
        return Err(Refusal::invalid(
            "resources",
            format!("more than {MAX_MOVE_BATCH} resources"),
        ));
    }
    if resources.iter().collect::<HashSet<_>>().len() != resources.len() {
        return Err(Refusal::invalid("resources", "duplicate resource"));
    }
    tx.checked_session(to, to_expected)?;
    let mut pinned = HashSet::new();
    for pin in sources {
        tx.checked_session(pin.session, pin.expected)?;
        pinned.insert(pin.session);
    }
    for key in resources {
        let r = tx.resource(*key).ok_or(Refusal::NotFound)?;
        if r.session != to && !pinned.contains(&r.session) {
            return Err(Refusal::invalid(
                "sources",
                format!("source session {} of {key} is not pinned", r.session),
            ));
        }
    }
    let moves: Vec<(ResourceKey, SessionKey)> = resources.iter().map(|r| (*r, to)).collect();
    let undo = move_with_undo(tx, fresh, with_bound(tx, &moves))?;
    let revision = tx.session(to).map(|s| s.revision);
    let out = Out::ok(revision);
    Ok(match undo {
        Some(u) => out.with_undo(u),
        None => out,
    })
}

pub(super) fn organization_undo(
    tx: &mut Tx<'_>,
    fresh: &mut dyn FreshKeys,
    original: OperationId,
    expected: &[RevisionPin],
) -> Result<Out, Refusal> {
    let receipt = tx.org.receipt(&original).ok_or(Refusal::NotFound)?;
    let undo = receipt.undo.clone().ok_or_else(|| Refusal::Unsupported {
        capability: "undo".to_owned(),
    })?;
    for pin in undo.pins.iter().chain(expected) {
        let current = tx.revision_of(pin.record);
        if current != Some(pin.revision) {
            return Err(Refusal::Conflict {
                current: current.unwrap_or(Revision::ZERO),
            });
        }
    }
    let mut moves = Vec::new();
    let mut intake = Vec::new();
    let mut layouts = Vec::new();
    for edit in &undo.inverse {
        match edit {
            InverseEdit::Membership { resource, to } => {
                if tx.session(*to).is_none() {
                    return Err(Refusal::invalid(
                        "undo",
                        "the original session no longer exists",
                    ));
                }
                let pinned = RecordRef::Resource(*resource);
                if !undo.pins.iter().any(|pin| pin.record == pinned) {
                    require_beside_parent(tx, *resource)?;
                }
                moves.push((*resource, *to));
            }
            InverseEdit::Intake {
                session,
                awaiting_organization,
            } => intake.push((*session, *awaiting_organization)),
            InverseEdit::Arrangement { key, groups } => layouts.push((*key, groups)),
        }
    }
    let mut redo = move_with_undo(tx, fresh, exactly(&moves))?.unwrap_or(Undo {
        inverse: Vec::new(),
        pins: Vec::new(),
    });
    let mut touched = Vec::new();
    for (session, awaiting) in intake {
        let prior = tx
            .session(session)
            .ok_or(Refusal::NotFound)?
            .awaiting_organization;
        set_intake(tx, session, awaiting)?;
        redo.inverse.push(InverseEdit::Intake {
            session,
            awaiting_organization: prior,
        });
        touched.push(RecordRef::Session(session));
    }
    for (key, groups) in layouts {
        let a = tx.arrangement_mut(key).ok_or(Refusal::NotFound)?;
        a.groups.clone_from(groups);
        let (owner, revision) = (a.owner, a.revision);
        tx.events.push(Event::ArrangementChanged {
            key,
            owner,
            revision: Some(revision),
        });
        touched.push(RecordRef::Arrangement(key));
    }
    let records: Vec<RecordRef> = redo.pins.iter().map(|p| p.record).chain(touched).collect();
    redo.pins = tx.pins(records);
    Ok(Out::ok(None).with_undo(redo))
}
