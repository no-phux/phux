//! Actual native session bridge plus the ordinary host query/committed publisher.
use super::fixture::{Package, id, invoke, until, window};
use crate::features::plugins::dialogue::Waiting;
use phux_plugin::wire::Effect;
use phux_protocol::wire::frame::{FrameKind, PathKind, PathResults, PathRow, PathStatus};

fn query(d: &crate::desk::Desk) -> Option<u32> {
    match d.plugins.dialogue.as_ref()?.waiting {
        Some(Waiting::Paths { query, .. }) => Some(query),
        _ => None,
    }
}
fn answer(
    client: &phux_client_runtime::Client,
    request_id: u32,
    rows: Vec<PathRow>,
    status: PathStatus,
) {
    client
        .feed(FrameKind::PathResults {
            request_id,
            result: Ok(PathResults {
                root: "/captured".into(),
                parent: None,
                rows,
                status,
            }),
        })
        .unwrap();
}
fn row(path: String) -> PathRow {
    PathRow {
        path,
        kind: PathKind::File,
    }
}

#[test]
fn native_host_reads_keep_captured_cwd_and_central_drain_preserves_builtin_answers() {
    let package = Package::new(vec![
        Effect::FocusPane { pane: "@2".into() },
        Effect::ListPaths {
            query: "remote".into(),
        },
    ]);
    let (client, mut rt) = window();
    package.install(&mut rt);
    invoke(&mut rt);
    until(&mut rt, |d| query(d).is_some());
    let plugin = query(&rt.state).unwrap();
    assert_eq!(rt.state.shown_resource(), Some(&id(2)));
    rt.update(|d, tx| d.shortcut(crate::keys::Shortcut::InsertPath, tx));
    let frames = crate::wire_fixture::outbound(&client);
    let mut builtin = None;
    for frame in frames {
        if let FrameKind::PathQuery {
            request_id,
            root,
            query,
            host,
            ..
        } = frame
        {
            assert!(host.is_none());
            if request_id == plugin {
                assert_eq!(root, "/captured/1");
                assert_eq!(query, "remote");
            } else {
                assert_eq!(root, "/captured/2");
                builtin = Some(request_id);
            }
        }
    }
    let builtin = builtin.expect("ordinary builtin host query was admitted");
    assert_ne!(builtin, plugin);
    answer(
        &client,
        builtin,
        vec![row("/captured/2/native.rs".into())],
        PathStatus::Complete,
    );
    answer(
        &client,
        plugin,
        vec![row("/captured/1/remote.rs".into())],
        PathStatus::Complete,
    );
    until(&mut rt, super::done);
    assert_eq!(
        package.replies()[1]["result"]["value"]["paths"],
        serde_json::json!(["/captured/1/remote.rs"])
    );
    assert_eq!(
        rt.state.connection.paths.as_ref().unwrap().rows[0].0,
        "/captured/2/native.rs"
    );
}

#[test]
fn native_host_reads_refuse_warming_and_report_utf8_byte_truncation_truthfully() {
    let package = Package::new(vec![
        Effect::ListPaths {
            query: String::new(),
        },
        Effect::ListPaths {
            query: "item".into(),
        },
    ]);
    let (client, mut rt) = window();
    package.install(&mut rt);
    invoke(&mut rt);
    until(&mut rt, |d| query(d).is_some());
    let first = query(&rt.state).unwrap();
    answer(&client, first, Vec::new(), PathStatus::Warming);
    until(&mut rt, |d| query(d).is_some_and(|next| next != first));
    assert_eq!(package.replies()[0]["result"]["status"], "refused");
    let second = query(&rt.state).unwrap();
    let rows = (0..200)
        .map(|i| row(format!("/captured/1/item-{i}/{}.rs", "界".repeat(25))))
        .collect();
    answer(&client, second, rows, PathStatus::Complete);
    until(&mut rt, super::done);
    let replies = package.replies();
    let value = &replies[1]["result"]["value"];
    assert_eq!(value["truncated"], true);
    let paths = value["paths"].as_array().unwrap();
    assert!(!paths.is_empty());
    assert!(paths.len() <= 128);
    assert!(
        paths
            .iter()
            .map(|p| p.as_str().unwrap().len())
            .sum::<usize>()
            <= 8192
    );
}

#[test]
fn native_path_needles_never_replace_captured_root_or_host() {
    let needles = ["/", "../", "~/", "src/../../"];
    let package = Package::new(
        needles
            .iter()
            .map(|needle| Effect::ListPaths {
                query: (*needle).into(),
            })
            .collect(),
    );
    let (client, mut rt) = window();
    package.install(&mut rt);
    invoke(&mut rt);
    let mut previous = None;
    for needle in needles {
        until(&mut rt, |d| query(d).is_some() && query(d) != previous);
        let request = query(&rt.state).unwrap();
        let frames = crate::wire_fixture::outbound(&client);
        let dispatched = frames
            .into_iter()
            .find_map(|frame| match frame {
                FrameKind::PathQuery {
                    request_id,
                    root,
                    query,
                    host,
                    ..
                } if request_id == request => Some((root, query, host)),
                _ => None,
            })
            .expect("native literal host query");
        assert_eq!(dispatched, ("/captured/1".into(), needle.into(), None));
        answer(&client, request, Vec::new(), PathStatus::Complete);
        previous = Some(request);
    }
    until(&mut rt, super::done);
    assert_eq!(package.replies().len(), needles.len());
}

#[test]
fn native_screen_reads_original_committed_publication_not_predictive_or_later_focus() {
    let package = Package::new(vec![
        Effect::Input {
            title: "Continue committed screen read".into(),
            initial: String::new(),
        },
        Effect::FocusPane { pane: "@2".into() },
        Effect::ReadScreen,
    ]);
    let (client, mut rt) = window();
    package.install(&mut rt);
    invoke(&mut rt);
    until(&mut rt, super::prompt);
    let view = rt.state.connection.shown.as_ref().unwrap().view.unwrap();
    // A guess draws only once the program has echoed one.
    let _ = client.engine().unwrap().predict_view_text(view, "e".into());
    let _ = client.acquire_view(view);
    let epoch = client.connection_epoch();
    client
        .feed(FrameKind::ResourceOutput {
            terminal_id: id(1),
            stream_id: phux_protocol::ids::StreamId::new(1 + epoch * 100).unwrap(),
            bootstrap_id: phux_protocol::ids::BootstrapId::new(epoch).unwrap(),
            seq: 1,
            bytes: b"e".to_vec().into(),
        })
        .unwrap();
    let _ = client.acquire_view(view);
    assert!(
        client
            .engine()
            .unwrap()
            .predict_view_text(view, "PRIVATE_SPECULATIVE".into())
            .unwrap()
    );
    assert!(
        client
            .acquire_view(view)
            .unwrap()
            .row_text(1)
            .contains("PRIVATE_SPECULATIVE")
    );
    assert!(
        !client
            .publication()
            .acquire(&id(1))
            .unwrap()
            .row_text(1)
            .contains("PRIVATE_SPECULATIVE")
    );
    super::key(&mut rt, rune::Key::Enter);
    until(&mut rt, super::done);
    assert_eq!(rt.state.shown_resource(), Some(&id(2)));
    let replies = package.replies();
    let value = &replies[2]["result"]["value"];
    assert_eq!(value["kind"], "screen");
    let text = value["text"].as_str().unwrap();
    assert!(text.contains("extension fixture original"));
    assert!(!text.contains("later focus only"));
    assert!(!text.contains("PRIVATE_SPECULATIVE"));
}
