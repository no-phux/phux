use super::*;

fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("work/work-v1.sqlite")).unwrap();
    (dir, store)
}
fn take(store: &mut Store, holder: &str, paths: &[&str], exclusive: bool) -> ClaimOutcome {
    store
        .take_claim(&TakeClaim {
            holder: holder.into(),
            paths: paths.iter().map(|p| (*p).into()).collect(),
            exclusive,
            ttl_secs: 600,
            note: "test".into(),
        })
        .unwrap()
}
fn granted(store: &mut Store, holder: &str, paths: &[&str]) -> Vec<Claim> {
    let ClaimOutcome::Granted(claims) = take(store, holder, paths, true) else {
        panic!("free path")
    };
    claims
}
fn expire(store: &Store) {
    // Disposable regression fixture only, never live lease administration.
    store
        .conn
        .execute("UPDATE claim SET expires_at = 1", [])
        .unwrap();
}
#[test]
fn same_pane_children_cannot_implicitly_adopt_another_acquisition() {
    let (_dir, mut store) = store();
    let first = granted(&mut store, "pi@749", &["/r"]);
    assert!(matches!(
        take(&mut store, "child@749", &["/r"], true),
        ClaimOutcome::Conflict(_)
    ));
    assert!(matches!(
        take(&mut store, "child@749", &["/r/src"], true),
        ClaimOutcome::Conflict(_)
    ));
    assert_eq!(store.claims(&ClaimFilter::default()).unwrap(), first);
}
#[test]
fn a_stale_receipt_cannot_renew_or_release_a_replacement() {
    let (_dir, mut store) = store();
    let first = granted(&mut store, "@749", &["/r"]);
    let cleanup = ReleaseClaim {
        holder: "@749".into(),
        fence: first[0].fence,
    };
    expire(&store);
    let next = granted(&mut store, "@749", &["/r"]);
    assert!(next[0].fence > first[0].fence);
    assert!(matches!(
        store.renew_claim(&RenewClaim {
            holder: "@749".into(),
            fence: first[0].fence,
            ttl_secs: 900
        }),
        Err(Error::NoClaim { .. })
    ));
    assert_eq!(store.release_claim(&cleanup).unwrap(), 0);
    assert_eq!(store.claims(&ClaimFilter::default()).unwrap(), next);
}
#[test]
fn an_expired_renewal_never_creates_a_new_acquisition() {
    let (_dir, mut store) = store();
    let first = granted(&mut store, "a", &["/r"]);
    expire(&store);
    assert!(matches!(
        store.renew_claim(&RenewClaim {
            holder: "a".into(),
            fence: first[0].fence,
            ttl_secs: 900
        }),
        Err(Error::NoClaim { .. })
    ));
    assert!(store.claims(&ClaimFilter::default()).unwrap().is_empty());
}
#[test]
fn one_atomic_acquisition_has_one_fence_and_renews_as_a_whole() {
    let (_dir, mut store) = store();
    let first = granted(&mut store, "pi@749", &["/r/a", "/r/z", "/r/a"]);
    assert_eq!(first.len(), 2);
    assert_eq!(first[0].fence, first[1].fence);
    let renewed = store
        .renew_claim(&RenewClaim {
            holder: "@749".into(),
            fence: first[0].fence,
            ttl_secs: 1200,
        })
        .unwrap();
    assert_eq!(renewed.len(), 2);
    for (before, after) in first.iter().zip(&renewed) {
        assert_eq!(before.fence, after.fence);
        assert_eq!(before.path, after.path);
        assert_eq!(before.note, after.note);
        assert_eq!(before.exclusive, after.exclusive);
        assert!(after.expires_at > before.expires_at);
    }
}
#[test]
fn foreign_receipts_and_repeated_cleanup_cannot_remove_live_work() {
    let (_dir, mut store) = store();
    let first = granted(&mut store, "@749", &["/r/a", "/r/b"]);
    let fence = first[0].fence;
    assert!(matches!(
        store.renew_claim(&RenewClaim {
            holder: "@730".into(),
            fence,
            ttl_secs: 100
        }),
        Err(Error::NoClaim { .. })
    ));
    assert_eq!(
        store
            .release_claim(&ReleaseClaim {
                holder: "@730".into(),
                fence
            })
            .unwrap(),
        0
    );
    assert_eq!(store.claims(&ClaimFilter::default()).unwrap(), first);
    let cleanup = ReleaseClaim {
        holder: "pi@749".into(),
        fence,
    };
    assert_eq!(store.release_claim(&cleanup).unwrap(), 2);
    assert_eq!(store.release_claim(&cleanup).unwrap(), 0);
}
#[test]
fn shared_leases_coexist_and_conflicting_batches_change_nothing() {
    let (_dir, mut store) = store();
    assert!(matches!(
        take(&mut store, "a", &["/r"], false),
        ClaimOutcome::Granted(_)
    ));
    assert!(matches!(
        take(&mut store, "b", &["/r/x"], false),
        ClaimOutcome::Granted(_)
    ));
    assert!(matches!(
        take(&mut store, "a", &["/r"], false),
        ClaimOutcome::Conflict(_)
    ));
    assert!(matches!(
        take(&mut store, "c", &["/elsewhere", "/r/y"], true),
        ClaimOutcome::Conflict(_)
    ));
    assert!(
        store
            .claims(&ClaimFilter {
                path: Some("/elsewhere".into()),
                holder: None
            })
            .unwrap()
            .is_empty()
    );
    assert!(matches!(
        take(&mut store, "c", &["/r-other"], true),
        ClaimOutcome::Granted(_)
    ));
}
#[test]
fn expiry_allows_a_fresh_holder_and_fences_survive_reopening() {
    let (dir, mut store) = store();
    let first = granted(&mut store, "a", &["/r"]);
    expire(&store);
    drop(store);
    let mut store = Store::open(&dir.path().join("work/work-v1.sqlite")).unwrap();
    let next = granted(&mut store, "b", &["/r"]);
    assert!(next[0].fence > first[0].fence);
}
#[test]
fn root_aliases_and_non_normalized_paths_are_rejected() {
    for bad in ["relative", "/", "//", "///", "/a/../b", "/a//b", "/a/./b"] {
        assert!(parse_path(bad).is_err(), "{bad}");
    }
    assert_eq!(parse_path("/a/b/").unwrap(), "/a/b");
    assert!(overlaps("/a", "/a/b") && overlaps("/a/b", "/a") && !overlaps("/a", "/ab"));
}
#[test]
fn invalid_lifetimes_and_fences_do_not_mutate_a_lease() {
    let (_dir, mut store) = store();
    let first = granted(&mut store, "a", &["/r"]);
    for ttl_secs in [0, MAX_CLAIM_SECS + 1] {
        assert!(
            store
                .renew_claim(&RenewClaim {
                    holder: "a".into(),
                    fence: first[0].fence,
                    ttl_secs
                })
                .is_err()
        );
    }
    for fence in [0, u64::MAX] {
        assert!(
            store
                .release_claim(&ReleaseClaim {
                    holder: "a".into(),
                    fence
                })
                .is_err()
        );
    }
    assert_eq!(store.claims(&ClaimFilter::default()).unwrap(), first);
}
