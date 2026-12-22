use super::*;

/// Whether a pane this supervisor would call its own runs in `name`.
fn live(state: &SharedState, running: &BTreeMap<String, Unit>, name: &str) -> bool {
    let own = running.get(name).and_then(|unit| unit.own);
    own.is_some_and(|own| state.with(|s| is_live(s, own)))
}

fn panes(state: &SharedState, name: &str) -> Vec<phux_core::ids::ResourceId> {
    state.with(|s| {
        let session = s.sessions().find_by_name(name);
        session.map_or_else(Vec::new, |id| s.sessions().terminal_members(id))
    })
}

fn sleeper(name: &str) -> BTreeMap<String, Vec<String>> {
    let command = ["/bin/sh", "-c", "exec sleep 30"].map(str::to_owned);
    units(
        &[],
        &[ProducerConfigEntry {
            name: name.to_owned(),
            command: command.into(),
        }],
    )
}

fn engine_state() -> SharedState {
    let state = SharedState::new();
    state.set_terminal_engine(Arc::new(phux_terminal::TerminalEngine));
    state
}

fn tick_now(
    state: &SharedState,
    wanted: BTreeMap<String, Vec<String>>,
    running: &mut BTreeMap<String, Unit>,
    token: &CancellationToken,
) {
    tick(
        state,
        wanted,
        running,
        &BTreeSet::new(),
        Instant::now(),
        token,
    );
}

/// Every session of these names is gone soon.
async fn gone(state: &SharedState, names: &[&str]) -> bool {
    for _ in 0..100 {
        if state.with(|s| names.iter().all(|n| s.sessions().find_by_name(n).is_none())) {
            return true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    false
}

/// A reload that adds entries starts their sessions, a `phux` producer
/// on the server's own binary and any other command as given; one that
/// drops them closes the sessions.
#[tokio::test(flavor = "current_thread")]
async fn reload_adds_and_removes_standing_mirrors_and_producers() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().expect("tempdir");
    let fake = dir.path().join("phux");
    std::fs::write(&fake, "#!/bin/sh\nexec sleep 30\n").expect("write");
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    crate::runtime::test_support::local(async move {
        let state = SharedState::new();
        state.set_terminal_engine(Arc::new(phux_terminal::TerminalEngine));
        state.with_mut(|s| s.config_mut().native_host_executable = Some(fake));
        let token = CancellationToken::new();
        let mirror = MirrorConfigEntry {
            target: "display".to_owned(),
            format: None,
            quality: None,
            max_width: None,
            interval_ms: None,
        };
        let producer = |name: &str, command: &[&str]| ProducerConfigEntry {
            name: name.to_owned(),
            command: command.iter().map(|w| (*w).to_owned()).collect(),
        };
        let producers = [
            producer("feed", &["phux", "agent", "doc", "notifications"]),
            producer("Sleep", &["/bin/sh", "-c", "exec sleep 30"]),
            producer("empty", &[]),
        ];
        let names = ["mirror-display", "producer-feed", "producer-sleep"];
        let wanted = units(&[mirror], &producers);
        assert_eq!(wanted.keys().map(String::as_str).collect::<Vec<_>>(), names);
        let mut slots = BTreeMap::new();
        tick(
            &state,
            wanted,
            &mut slots,
            &BTreeSet::new(),
            Instant::now(),
            &token,
        );
        for name in names {
            assert!(live(&state, &slots, name), "{name} started");
        }
        tick(
            &state,
            BTreeMap::new(),
            &mut slots,
            &BTreeSet::new(),
            Instant::now(),
            &token,
        );
        assert!(
            gone(&state, &names).await,
            "removed entries' sessions close"
        );
        token.cancel();
    })
    .await;
}

/// An adopted `phux` producer keeps running until `phux update` replaces
/// the binary under it; then it is restarted on the installed one. One
/// this supervisor started is left alone.
#[tokio::test(flavor = "current_thread")]
async fn an_adopted_producer_on_a_replaced_binary_restarts() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().expect("tempdir");
    let fake = dir.path().join("phux");
    let sleep = ["/bin/sleep", "/usr/bin/sleep"]
        .into_iter()
        .find(|p| std::path::Path::new(p).exists())
        .expect("sleep");
    // macOS kills a copied system binary: link it, swap in a script.
    std::os::unix::fs::symlink(sleep, &fake).expect("link");
    crate::runtime::test_support::local(async move {
        let state = SharedState::new();
        state.set_terminal_engine(Arc::new(phux_terminal::TerminalEngine));
        state.with_mut(|s| s.config_mut().native_host_executable = Some(fake.clone()));
        let token = CancellationToken::new();
        let producer = ProducerConfigEntry {
            name: "feed".to_owned(),
            command: vec!["phux".to_owned(), "30".to_owned()],
        };
        let wanted = units(&[], &[producer]);
        let name = "producer-feed";
        let none = BTreeSet::new();
        let mut started = BTreeMap::new();
        tick(
            &state,
            wanted.clone(),
            &mut started,
            &none,
            Instant::now(),
            &token,
        );
        assert!(live(&state, &started, name));
        let first = panes(&state, name);
        // A hot upgrade's supervisor has to recognize what it finds running.
        let mut adopted = BTreeMap::new();
        tick_now(&state, wanted.clone(), &mut adopted, &token);
        assert_eq!(panes(&state, name), first, "recognized, not restarted");
        assert!(outdated(&state, &wanted, &adopted).await.is_empty());
        let next = dir.path().join("phux.new");
        std::fs::write(&next, "#!/bin/sh\nexec sleep 30\n").expect("write");
        std::fs::set_permissions(&next, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        std::fs::rename(&next, &fake).expect("swap");
        assert!(
            outdated(&state, &wanted, &started).await.is_empty(),
            "started here"
        );
        let found = outdated(&state, &wanted, &adopted).await;
        assert_eq!(found.iter().map(String::as_str).collect::<Vec<_>>(), [name]);
        tick(&state, wanted, &mut adopted, &found, Instant::now(), &token);
        assert!(live(&state, &adopted, name), "restarted");
        assert_ne!(panes(&state, name), first, "on a new pane");
        token.cancel();
    })
    .await;
}

/// A session a person named like a standing one is theirs: `phux new -s
/// mirror-notes` with no mirror configured, and one that has the very name of
/// an entry. Neither is stopped, and no producer starts inside it.
#[tokio::test(flavor = "current_thread")]
async fn a_session_that_only_shares_the_name_is_never_touched() {
    crate::runtime::test_support::local(async move {
        let state = engine_state();
        let engine = CancellationToken::new();
        for name in ["mirror-notes", "producer-feed"] {
            let _ = state.with_mut(|s| {
                let pane = s.seed_session(name).1;
                let handle = crate::runtime::apps::terminal::test_support::detached_terminal();
                s.register_resource_handle(pane, handle, engine.clone())
            });
        }
        let mut running = BTreeMap::new();
        let token = CancellationToken::new();
        for wanted in [sleeper("feed"), sleeper("feed"), BTreeMap::new()] {
            tick_now(&state, wanted, &mut running, &token);
            assert!(!engine.is_cancelled(), "a person's session is left alone");
            assert_eq!(panes(&state, "producer-feed").len(), 1, "nothing joins it");
        }
        token.cancel();
    })
    .await;
}

/// A person's pane beside a producer's outlives the entry, and so does a
/// standing session they renamed.
#[tokio::test(flavor = "current_thread")]
async fn removing_an_entry_closes_only_its_own_pane() {
    crate::runtime::test_support::local(async move {
        let state = engine_state();
        let token = CancellationToken::new();
        let mut running = BTreeMap::new();
        let mut wanted = sleeper("feed");
        wanted.extend(sleeper("tv"));
        tick_now(&state, wanted, &mut running, &token);
        let split = state.with_mut(|s| {
            let session = s.sessions().find_by_name("producer-feed")?;
            let _ = s.rename_session("producer-tv", "tv");
            s.add_pane_to_session(session)
        });
        assert!(split.is_some());
        tick_now(&state, BTreeMap::new(), &mut running, &token);
        for _ in 0..100 {
            if panes(&state, "producer-feed").len() == 1 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert_eq!(panes(&state, "producer-feed"), Vec::from_iter(split));
        assert_eq!(panes(&state, "tv").len(), 1, "a renamed one is theirs");
        token.cancel();
    })
    .await;
}

/// A supervisor that starts after a hot upgrade stops what the one before it
/// started, once it has seen the entry that asks for it.
#[tokio::test(flavor = "current_thread")]
async fn a_recognized_pane_closes_when_its_entry_goes() {
    crate::runtime::test_support::local(async move {
        let state = engine_state();
        let token = CancellationToken::new();
        tick_now(&state, sleeper("feed"), &mut BTreeMap::new(), &token);
        let mut next = BTreeMap::new();
        tick_now(&state, sleeper("feed"), &mut next, &token);
        assert_eq!(panes(&state, "producer-feed").len(), 1);
        tick_now(&state, BTreeMap::new(), &mut next, &token);
        assert!(gone(&state, &["producer-feed"]).await);
        token.cancel();
    })
    .await;
}
