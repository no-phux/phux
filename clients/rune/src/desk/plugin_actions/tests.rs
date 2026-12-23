use super::*;
use std::sync::mpsc::channel;

use crate::desk::Shown;
use crate::palette::Target;
use crate::test_support::terminal::Replica;

fn await_legacy(desk: &mut Desk) {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while desk.plugins.actions.running.is_some() || !desk.plugins.actions.retired.is_empty() {
        desk.pump_plugin_actions();
        assert!(
            std::time::Instant::now() < deadline,
            "legacy owner did not settle"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn desk_with_client() -> Desk {
    let replica = Replica::new(85, 24, 2);
    let mut desk = crate::test_support::window();
    desk.connection.epoch = replica.client.connection_epoch();
    desk.connection.status = Status::Attached;
    replica.attach(&mut desk);
    desk.connection.action_transport = Some("quic");
    desk.machines.current = Some("remote-a".into());
    desk.connection.shown = Some(replica.shown());
    desk
}

#[test]
fn detached_rune_omits_previous_client_target() {
    let mut desk = desk_with_client();
    let observed =
        serde_json::to_value(desk.capture_plugin_context(ActionSource::RunePalette)).unwrap();
    assert_eq!(observed["source"], "rune_palette");
    assert_eq!(observed["client"], 1);
    assert_eq!(observed["target"]["session_name"], "budget");
    assert_eq!(observed["target"]["resource_handle"], "@1");
    assert_eq!(observed["target"]["route"], "remote-a");
    assert!(observed["target"].get("authority").is_none());
    assert!(observed["target"].get("workspace").is_none());
    assert!(observed["target"].get("host").is_none());
    desk.connection.epoch += 1;
    let stale =
        serde_json::to_value(desk.capture_plugin_context(ActionSource::RunePalette)).unwrap();
    assert_eq!(stale["target"], serde_json::json!({}));
    assert!(stale.get("client").is_none());
}

#[test]
fn refreshing_the_catalog_preserves_a_nondefault_keyboard_pick_by_id() {
    let mut desk = crate::test_support::window();
    let item = |id: &str, title: &str| ConfiguredAction {
        plugin: "proof.rune".into(),
        id: id.into(),
        title: title.into(),
    };
    let first = item("first", "Test catalog alpha");
    let selected = item("selected", "Test catalog bravo");
    desk.palette_open = true;
    desk.palette_query.text = "Test catalog".into();
    desk.plugins.actions.catalog = vec![first.clone(), selected.clone()];
    desk.palette_picked = 1;
    assert_eq!(
        desk.palette_hits()[1].item.target,
        Target::Extension(selected.clone(), 0)
    );
    let entries = [first, item("inserted", "Test catalog amber"), selected.clone()].into_iter().map(|action| phux_plugin::catalog::CatalogEntry {
        id: phux_plugin::catalog::ContributionId::action(action.plugin, action.id.clone()),
        plugin_root: std::path::PathBuf::new(),
        contribution: phux_plugin::catalog::Contribution::Action(serde_json::from_value(serde_json::json!({"id":action.id,"title":action.title,"contexts":[],"command":["true"]})).unwrap()),
    }).collect();
    desk.install_action_catalog(Ok(contributions::Loaded {
        snapshot: phux_plugin::catalog::CatalogSnapshot {
            generation: 1,
            rows: Vec::new(),
            entries,
            manifests: Vec::new(),
        },
        keys: crate::keys::Keymap::default(),
    }));
    assert_eq!(
        desk.palette_hits()[desk.palette_picked].item.target,
        Target::Extension(selected, 1)
    );
}

#[test]
fn rune_palette_runs_the_configured_child_with_the_committed_target() {
    let fixture = tempfile::tempdir().unwrap();
    let path = fixture.path();
    let config = path.join("config.toml");
    std::fs::write(&config, "[[plugins]]\nmanifest = 'phux-plugin.toml'\n").unwrap();
    std::fs::write(
        path.join("phux-plugin.toml"),
        r#"
id = "proof.rune"
name = "Proof"
version = "1.0.0"
min_phux_version = "0.0.2"
[[actions]]
id = "context"
title = "Plugin Context Evidence"
command = ["/bin/sh", "-c", 'test "$PHUX_SOCKET" = /dev/null/phux-action.sock || exit 42; test -z "$PHUX_WS_TOKENS$PHUX_WS_TLS_KEY" || exit 43; while ! test -f continue; do sleep 0.05; done; printf "%s" "$PHUX_ACTION_CONTEXT" > context.json']
"#,
    )
    .unwrap();
    let mut desk = desk_with_client();
    desk.plugins.actions.config = config;
    desk.plugins.actions.log = path.join("plugin-runs.ndjson");
    desk.toggle_palette();
    let delivery = desk.plugins.actions.loading.take().unwrap();
    let catalog = delivery.recv_timeout(Duration::from_secs(5)).unwrap();
    let (send, recv) = channel();
    send.send(catalog).unwrap();
    desk.plugins.actions.loading = Some(recv);
    assert!(desk.pump_plugin_actions());
    desk.palette_query.text = "Plugin Context Evidence".into();
    let hits = desk.palette_hits();
    assert!(matches!(&hits[0].item.target, Target::Extension(action, _) if action.id == "context"));
    let drawn = hits[0].item.target.clone();
    desk.palette_run_target(drawn, &mut rune::Tx::default());
    assert!(!desk.palette_open);
    assert!(desk.plugins.actions.running.is_some());
    desk.connection.shown = Some(Shown {
        resource: ResourceId::local(2),
        view: None,
    });
    std::fs::write(path.join("continue"), "").unwrap();
    await_legacy(&mut desk);
    let captured: serde_json::Value =
        serde_json::from_slice(&std::fs::read(path.join("context.json")).unwrap()).unwrap();
    assert_eq!(captured["source"], "rune_palette");
    assert_eq!(captured["client"], 1);
    assert_eq!(captured["target"]["resource_handle"], "@1");
    assert_eq!(captured["target"]["route"], "remote-a");
    assert_eq!(captured["target"]["transport"], "quic");
    assert!(captured["target"].get("entry").is_none());
}

/// The window reads the plugin catalog again every second. Reading back the
/// same catalog is no news: an idle window must not lay out and paint once a
/// second for it (phux-kw8z8.11).
#[test]
fn rereading_the_same_catalog_changes_nothing_on_screen() -> Result<(), String> {
    let mut desk = crate::test_support::window();
    let deliver = |desk: &mut Desk| {
        let (send, recv) = channel();
        let loaded = contributions::Loaded {
            snapshot: phux_plugin::catalog::CatalogSnapshot {
                generation: 1,
                rows: Vec::new(),
                entries: Vec::new(),
                manifests: Vec::new(),
            },
            keys: crate::keys::Keymap::default(),
        };
        send.send(Ok(loaded)).map_err(|e| e.to_string())?;
        desk.plugins.actions.loading = Some(recv);
        Ok::<_, String>(desk.pump_plugin_actions())
    };
    if !deliver(&mut desk)? {
        return Err("the first catalog was not news".into());
    }
    if deliver(&mut desk)? {
        return Err("the same catalog again asked for a frame".into());
    }
    Ok(())
}

/// A plugin acts on what it is told: the session is its pane's, whichever
/// session the window is on its way to.
#[test]
fn a_target_names_the_session_its_pane_is_in() -> Result<(), serde_json::Error> {
    let replica = Replica::home_only(85, 24, 2, 2);
    let mut desk = replica.window();
    desk.connection.epoch = replica.client.connection_epoch();
    desk.show(&ResourceId::local(1), "budget");
    desk.show(&ResourceId::local(2), "s2");
    assert_eq!(replica.client.selected_session(), Some(2));
    let context = desk.capture_plugin_context(ActionSource::RunePalette);
    let observed = serde_json::to_value(context)?;
    assert_eq!(observed["target"]["resource_handle"], "@1");
    assert_eq!(observed["target"]["session_name"], "budget");
    assert_eq!(observed["target"]["session_handle"], 1);
    Ok(())
}
