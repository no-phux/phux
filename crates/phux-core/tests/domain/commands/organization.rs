//! Organization: extracted from the shared module.
use super::*;

// ---- membership ------------------------------------------------------------

/// Two persistent sessions `a` and `b`, with `a` holding two shells laid out
/// as one horizontal split of `ratio` in group `[5; 16]`.
fn two_sessions_with_a_split(ratio: f32) -> (Harness, SessionKey, SessionKey, [ResourceKey; 2]) {
    let mut h = Harness::new();
    let a = h.create_session("a", SessionLifetime::Persistent);
    let b = h.create_session("b", SessionLifetime::Persistent);
    let r1 = h.shell_in(a);
    let r2 = h.shell_in(a);
    h.run(Op::ArrangementReplace {
        owner: ArrangementOwner::Session(a),
        expected: Revision::FIRST,
        groups: vec![split_group(ratio, r1, r2)],
        slot_tabs: false,
    })
    .expect("arrangement");
    (h, a, b, [r1, r2])
}

fn split_group(ratio: f32, r1: ResourceKey, r2: ResourceKey) -> Group {
    Group {
        locked: false,
        id: [5; 16],
        name: None,
        tree: LayoutNode::Split {
            dir: SplitDir::Horizontal,
            ratio,
            left: Box::new(LayoutNode::Leaf(EntryRef::member([1; 16], r1))),
            right: Box::new(LayoutNode::Leaf(EntryRef::member([2; 16], r2))),
        },
    }
}

#[test]
pub(super) fn resource_move_refusals_and_ephemeral_source_deletion() {
    let mut h = Harness::new();
    let quick = h.create_session("quick", SessionLifetime::Ephemeral);
    let dest = h.create_session("dest", SessionLifetime::Persistent);
    let r = h.session(quick).members[0];
    let (rq, rd) = (h.session(quick).revision, h.session(dest).revision);

    assert_eq!(
        h.run(Op::ResourceMove {
            resource: r,
            from: dest,
            from_expected: rd,
            to: quick,
            to_expected: rq,
        })
        .err(),
        Some(Refusal::Conflict {
            current: h.resource(r).revision
        }),
        "the caller's idea of the source is stale"
    );
    assert_eq!(
        h.run(Op::ResourceMove {
            resource: r,
            from: quick,
            from_expected: rq,
            to: dest,
            to_expected: rd.next(),
        })
        .err(),
        Some(Refusal::Conflict { current: rd })
    );
    assert_eq!(
        h.run(Op::ResourceMove {
            resource: r,
            from: quick,
            from_expected: rq,
            to: SessionKey::from_bytes([7; 16]),
            to_expected: rd,
        })
        .err(),
        Some(Refusal::NotFound)
    );
    let applied = h.move_resource(r, quick, dest).expect("move");
    assert!(applied.effects.is_empty(), "a move never touches execution");
    assert!(h.reg.org().session(&quick).is_none(), "emptied ephemeral");
    assert_eq!(h.session(dest).members, vec![r]);
    assert!(
        applied
            .transition
            .events
            .iter()
            .any(|e| matches!(e, Event::SessionDeleted { key, .. } if *key == quick))
    );
}

#[test]
pub(super) fn moving_out_prunes_the_source_arrangement() {
    let (mut h, a, b, [r1, r2]) = two_sessions_with_a_split(0.5);
    let ak = h.session(a).arrangement.expect("linked");
    h.move_resource(r1, a, b).expect("move");
    let arrangement = h.reg.org().arrangement(&ak).expect("kept");
    assert_eq!(arrangement.resources(), vec![r2]);
    assert_eq!(arrangement.revision, Revision(3));
}

#[test]
pub(super) fn undoing_a_move_restores_the_source_placement() {
    let (mut h, a, b, [r1, r2]) = two_sessions_with_a_split(0.3);
    let ak = h.session(a).arrangement.expect("linked");
    let moved = h.move_resource(r1, a, b).expect("move");
    h.undo(moved.operation).expect("undo");
    assert_eq!(h.resource(r1).session, a);
    let arrangement = h.reg.org().arrangement(&ak).expect("kept");
    assert_eq!(
        arrangement.groups,
        vec![split_group(0.3, r1, r2)],
        "the pane is back where it was"
    );
}

#[test]
pub(super) fn undoing_a_move_out_of_a_deleted_session_refuses() {
    let mut h = Harness::new();
    let quick = h.create_session("quick", SessionLifetime::Ephemeral);
    let dest = h.create_session("dest", SessionLifetime::Persistent);
    let r = h.session(quick).members[0];
    let moved = h.move_resource(r, quick, dest).expect("move");
    assert!(
        h.reg.org().session(&quick).is_none(),
        "the empty ephemeral went"
    );
    assert_eq!(
        h.undo(moved.operation).err(),
        Some(Refusal::InvalidArgument {
            field: "undo",
            reason: "the original session no longer exists".to_owned(),
        })
    );
    assert_eq!(h.resource(r).session, dest, "nothing is resurrected");
}

#[test]
pub(super) fn move_many_is_atomic_and_bounded() {
    let mut h = Harness::new();
    let a = h.create_session("a", SessionLifetime::Persistent);
    let b = h.create_session("b", SessionLifetime::Persistent);
    let dest = h.create_session("dest", SessionLifetime::Persistent);
    let ra = h.shell_in(a);
    let rb = h.shell_in(b);
    let pins = |h: &Harness| {
        vec![
            SourcePin {
                session: a,
                expected: h.session(a).revision,
            },
            SourcePin {
                session: b,
                expected: h.session(b).revision,
            },
        ]
    };
    let rd = h.session(dest).revision;

    let all = pins(&h);
    for (resources, sources) in [
        (vec![], all.clone()),
        (vec![ra, ra], all.clone()),
        (vec![ResourceKey::from_bytes([0; 16]); 300], all.clone()),
        (vec![ra, rb], all[..1].to_vec()),
    ] {
        let refused = h.run(Op::ResourceMoveMany {
            resources,
            sources,
            to: dest,
            to_expected: rd,
        });
        assert!(
            matches!(refused, Err(Refusal::InvalidArgument { .. })),
            "{refused:?}"
        );
    }
    let mut stale = pins(&h);
    stale[1].expected = stale[1].expected.next();
    assert!(matches!(
        h.run(Op::ResourceMoveMany {
            resources: vec![ra, rb],
            sources: stale,
            to: dest,
            to_expected: rd,
        }),
        Err(Refusal::Conflict { .. })
    ));
    assert_eq!(
        h.run(Op::ResourceMoveMany {
            resources: vec![ra, ResourceKey::from_bytes([0; 16])],
            sources: pins(&h),
            to: dest,
            to_expected: rd,
        })
        .err(),
        Some(Refusal::NotFound),
        "one missing target refuses the whole batch"
    );

    h.run(Op::ResourceMoveMany {
        resources: vec![ra, rb],
        sources: pins(&h),
        to: dest,
        to_expected: rd,
    })
    .expect("move many");
    assert_eq!(h.session(dest).members, vec![ra, rb]);
    assert_eq!(h.session(dest).revision, rd.next(), "one bump per record");
}

// ---- intake and undo -------------------------------------------------------

#[test]
pub(super) fn undo_restores_membership_only_while_revisions_match() {
    let mut h = Harness::new();
    let a = h.create_session("a", SessionLifetime::Persistent);
    let b = h.create_session("b", SessionLifetime::Persistent);
    let r = h.shell_in(a);
    let moved = h.move_resource(r, a, b).expect("move");
    let receipt = moved.transition.receipt.clone().expect("receipt");
    assert!(receipt.undo.is_some());

    let undone = h.undo(moved.operation).expect("undo");
    assert_eq!(h.resource(r).session, a);
    assert!(undone.effects.is_empty(), "undo never touches execution");

    // The state moved on, so undoing the move again conflicts.
    assert!(matches!(
        h.undo(moved.operation),
        Err(Refusal::Conflict { .. })
    ));
    // Undoing the undo redoes the move.
    h.undo(undone.operation).expect("redo");
    assert_eq!(h.resource(r).session, b);

    assert_eq!(
        h.undo(phux_core::OperationId::from_bytes([0; 16])).err(),
        Some(Refusal::NotFound)
    );
    let rename = h
        .run(Op::SessionRename {
            session: a,
            name: "renamed".to_owned(),
        })
        .expect("rename");
    assert!(matches!(
        h.undo(rename.operation),
        Err(Refusal::Unsupported { .. })
    ));
}

#[test]
pub(super) fn inbox_resolve_clears_intake_and_undo_restores_it() {
    let mut h = Harness::new();
    let s = h.create_session("imported", SessionLifetime::Persistent);
    // Mark it imported the way migration does: a committed record write.
    let mut record = h.session(s);
    record.awaiting_organization = true;
    record.revision = record.revision.next();
    h.reg.commit(&phux_core::Transition {
        deltas: vec![phux_core::Delta::PutSession(record)],
        events: vec![],
        receipt: None,
    });
    let rev = h.session(s).revision;
    assert_eq!(
        h.run(Op::InboxResolve {
            session: s,
            expected: rev.next(),
        })
        .err(),
        Some(Refusal::Conflict { current: rev })
    );
    let resolved = h
        .run(Op::InboxResolve {
            session: s,
            expected: rev,
        })
        .expect("resolve");
    assert!(!h.session(s).awaiting_organization);
    assert!(resolved.transition.events.iter().any(|e| matches!(
        e,
        Event::SessionIntakeChanged {
            awaiting_organization: false,
            ..
        }
    )));
    h.undo(resolved.operation).expect("undo");
    assert!(h.session(s).awaiting_organization);
}

// ---- arrangements ----------------------------------------------------------

#[test]
pub(super) fn arrangement_replace_validates_members_and_revisions() {
    let mut h = Harness::new();
    // The Inbox of a bare organization has no arrangement yet, so the first
    // replace creates it.
    let a = h.inbox();
    let b = h.create_session("b", SessionLifetime::Persistent);
    let mine = h.shell_in(a);
    let theirs = h.shell_in(b);
    let group = |resource, entry| Group {
        locked: false,
        id: [entry; 16],
        name: Some("main".to_owned()),
        tree: LayoutNode::Leaf(EntryRef::member([entry; 16], resource)),
    };
    let owner = ArrangementOwner::Session(a);

    assert!(matches!(
        h.run(Op::ArrangementReplace {
            owner,
            expected: Revision::ZERO,
            groups: vec![group(theirs, 1)],
            slot_tabs: false,
        }),
        Err(Refusal::InvalidArgument {
            field: "groups",
            ..
        })
    ));
    assert!(matches!(
        h.run(Op::ArrangementReplace {
            owner,
            expected: Revision::ZERO,
            groups: vec![group(mine, 1), group(mine, 1)],
            slot_tabs: false,
        }),
        Err(Refusal::InvalidArgument { .. })
    ));
    assert_eq!(
        h.run(Op::ArrangementReplace {
            owner,
            expected: Revision::FIRST,
            groups: vec![group(mine, 1)],
            slot_tabs: false,
        })
        .err(),
        Some(Refusal::Conflict {
            current: Revision::ZERO
        })
    );
    let applied = h
        .run(Op::ArrangementReplace {
            owner,
            expected: Revision::ZERO,
            groups: vec![group(mine, 1)],
            slot_tabs: false,
        })
        .expect("create");
    let Reply::Ok { created, revision } = applied.reply else {
        panic!("expected Ok");
    };
    assert_eq!(revision, Some(Revision::FIRST));
    assert_eq!(h.session(a).arrangement, created.arrangement);
    h.run(Op::ArrangementReplace {
        owner,
        expected: Revision::FIRST,
        groups: vec![],
        slot_tabs: false,
    })
    .expect("replace");
    assert!(matches!(
        h.run(Op::ArrangementReplace {
            owner: ArrangementOwner::Workspace(phux_core::WorkspaceKey::from_bytes([1; 16])),
            expected: Revision::ZERO,
            groups: vec![],
            slot_tabs: false,
        }),
        Err(Refusal::Unsupported { .. })
    ));
}

// ---- retries ---------------------------------------------------------------

#[test]
pub(super) fn retries_replay_the_receipt_and_reject_a_changed_payload() {
    let mut h = Harness::new();
    let operation = h.next_op();
    let cmd = Command {
        operation,
        op: create("work", SessionLifetime::Persistent, Some(shell())),
    };
    let owner = Actor::owner();
    let first = h.run_cmd(&owner, &cmd).expect("first");
    let again = h.run_cmd(&owner, &cmd).expect("retry");
    assert!(again.replayed);
    assert_eq!(again.reply, first.reply);
    assert!(again.effects.is_empty() && again.transition.is_empty());
    assert_eq!(h.reg.org().sessions().count(), 2, "no second session");

    let changed = Command {
        operation,
        op: create("other", SessionLifetime::Persistent, None),
    };
    assert_eq!(
        h.run_cmd(&owner, &changed).err(),
        Some(Refusal::DuplicateOperation)
    );
}

#[test]
pub(super) fn a_locked_tab_refuses_close_until_unlocked_but_not_a_session_kill() {
    let mut h = Harness::new();
    let s = h.create_session("work", SessionLifetime::Persistent);
    let (r1, r2) = (h.shell_in(s), h.shell_in(s));
    let tab = |id: u8, entry: u8, r| Group {
        id: [id; 16],
        name: None,
        tree: LayoutNode::Leaf(EntryRef::member([entry; 16], r)),
        locked: false,
    };
    let owner = ArrangementOwner::Session(s);
    h.run(Op::ArrangementReplace {
        owner,
        expected: Revision::FIRST,
        groups: vec![tab(5, 1, r1), tab(6, 2, r2)],
        slot_tabs: false,
    })
    .expect("arrangement");
    let lock = |locked| Op::ArrangementLock {
        owner,
        group: [5; 16],
        locked,
    };
    let terminate = |resource| Op::ResourceTerminate {
        resource,
        activation: A1,
        mode: TerminateMode::Graceful,
    };
    h.run(lock(true)).expect("lock");
    let ak = h.session(s).arrangement.expect("linked");
    let refused = |h: &mut Harness, op| matches!(h.run(op), Err(Refusal::InvalidArgument { .. }));

    assert!(refused(&mut h, terminate(r1)), "its last pane is refused");
    h.run(terminate(r2)).expect("an unlocked tab still closes");
    let current = h.reg.org().arrangement(&ak).expect("kept").revision;
    let replace = |groups| Op::ArrangementReplace {
        owner,
        expected: current,
        groups,
        slot_tabs: false,
    };
    assert!(
        refused(&mut h, replace(vec![tab(6, 2, r2)])),
        "dropping it is refused"
    );
    h.run(replace(vec![tab(5, 1, r1), tab(6, 2, r2)]))
        .expect("a replace that keeps it");
    let groups = &h.reg.org().arrangement(&ak).expect("kept").groups;
    assert!(
        groups[0].locked,
        "a replace that omits the flag keeps the lock"
    );

    h.run(lock(false)).expect("unlock");
    h.run(terminate(r1)).expect("unlocked, it closes");
    h.run(lock(true)).expect("lock again");
    h.run(Op::SessionKill { session: s })
        .expect("a session kill overrides locks");
}

#[test]
pub(super) fn locked_tab_refuses_owner_resource_remove_but_allows_system_retirement() {
    let mut h = Harness::new();
    let s = h.create_session("work", SessionLifetime::Persistent);
    let reply = h
        .run(Op::ResourceCreate {
            session: Some(s),
            resource: NewResource {
                kind: ResourceKind::Terminal,
                name: None,
                launch: Some(phux_core::LaunchSpec::Terminal(
                    phux_core::TerminalLaunch::default(),
                )),
                on_exit: phux_core::ExitPolicy::Retain,
                parent: None,
                launch_mode: LaunchMode::Deferred,
            },
            placement: Some(phux_core::CreatePlacement::NewGroup),
        })
        .expect("deferred resource in new group")
        .reply;
    let phux_core::Reply::Ok { created, .. } = reply else {
        panic!("expected Reply::Ok");
    };
    let r = created.resource.expect("resource key");
    let ak = h.session(s).arrangement.expect("arrangement");
    let gid = h.reg.org().arrangement(&ak).expect("kept").groups[0].id;
    let owner = ArrangementOwner::Session(s);
    h.run(Op::ArrangementLock {
        owner,
        group: gid,
        locked: true,
    })
    .expect("lock");

    assert!(
        matches!(
            h.run(Op::ResourceRemove { resource: r }),
            Err(Refusal::InvalidArgument { .. })
        ),
        "owner removal of last inactive pane in a locked tab is refused"
    );

    // System retirement still succeeds (natural process exit / standing cleanup).
    h.run_as(&Actor::system(), Op::ResourceRemove { resource: r })
        .expect("system retirement overrides tab lock");
}

#[test]
pub(super) fn noop_resource_move_produces_no_undo_and_does_not_pin_destination_arrangement() {
    let mut h = Harness::new();
    let s1 = h.create_session("one", SessionLifetime::Persistent);
    let s2 = h.create_session("two", SessionLifetime::Persistent);
    let r1 = h.shell_in(s1);
    let r2 = h.shell_in(s2);
    let ak1 = h.session(s1).arrangement.expect("s1 arrangement");
    let rev1 = h.session(s1).revision;
    let arr_rev1 = h.reg.org().arrangement(&ak1).expect("arr1").revision;

    // Single no-op move: from == to produces no undo and bumps no revisions.
    let noop_applied = h
        .run(Op::ResourceMove {
            resource: r1,
            from: s1,
            from_expected: rev1,
            to: s1,
            to_expected: rev1,
        })
        .expect("noop move");
    let receipt = noop_applied
        .transition
        .receipt
        .as_ref()
        .expect("receipt stored");
    assert!(receipt.undo.is_none(), "no-op move must not record undo");
    assert_eq!(h.session(s1).revision, rev1);
    assert_eq!(
        h.reg.org().arrangement(&ak1).expect("arr1").revision,
        arr_rev1
    );

    // Batch move mixing an already-in-destination resource (r1) with a moved resource (r2):
    // must not snapshot or pin s1's untouched arrangement in Undo.
    let rev2 = h.session(s2).revision;
    let batch_applied = h
        .run(Op::ResourceMoveMany {
            resources: vec![r1, r2],
            sources: vec![
                SourcePin {
                    session: s1,
                    expected: rev1,
                },
                SourcePin {
                    session: s2,
                    expected: rev2,
                },
            ],
            to: s1,
            to_expected: rev1,
        })
        .expect("batch move");
    let batch_undo = batch_applied
        .transition
        .receipt
        .as_ref()
        .and_then(|r| r.undo.as_ref())
        .expect("batch undo");
    assert!(
        !batch_undo
            .pins
            .iter()
            .any(|p| p.record == phux_core::RecordRef::Arrangement(ak1)),
        "untouched destination arrangement must not be pinned by undo"
    );
}
