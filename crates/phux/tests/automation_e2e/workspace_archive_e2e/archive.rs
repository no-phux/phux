use super::*;

#[test]
#[ignore = "spawns real phux servers; run explicitly when validating workspace archives."]
fn archive_export_captures_a_real_split_tree_and_restore_replays_it() {
    let source = start("source");
    let dest = start("seed");
    let archive_dir = tempfile::tempdir().expect("archive tempdir");
    let source_archive = archive_dir.path().join("source.json");
    let cwd = archive_dir.path().to_string_lossy().into_owned();
    let source_socket = source.socket_text();
    let dest_socket = dest.socket_text();

    let created = ok(
        &[
            "new",
            "--socket",
            &source_socket,
            "--json",
            "-s",
            "split-bench",
            "--cwd",
            &cwd,
        ],
        None,
    );
    let created: Value = serde_json::from_str(&created).expect("new --json");
    let seed_pane = created["terminal_id"]
        .as_u64()
        .expect("new --json names the seed pane");
    // A placed pane writes a real two-leaf split into the arrangement.
    ok(
        &[
            "spawn",
            "--socket",
            &source_socket,
            "--target",
            &format!("@{seed_pane}"),
            "--split",
            "vertical",
            "--",
            "sleep",
            "30",
        ],
        None,
    );

    let assert_split = |archive: &Value, when: &str| {
        let window = &session_windows(archive, "split-bench")[0];
        assert_eq!(
            window["panes"].as_array().expect("panes array").len(),
            2,
            "the {when} window must carry both panes, not just the seed: {window}"
        );
        assert_eq!(
            window["layout"]["kind"], "split",
            "the {when} layout must be the real two-leaf split, not flattened: {window}"
        );
    };
    assert_split(&export(&source_socket, &source_archive, None), "saved");
    let summary = import_and_restore(&source_archive, &dest_socket, "split-bench", None);
    assert_eq!(summary["schema_version"], 2);
    let resaved = export(&dest_socket, &archive_dir.path().join("dest.json"), None);
    assert_split(&resaved, "round-tripped");
}

#[test]
#[ignore = "spawns real phux servers; run explicitly when validating workspace archives."]
fn import_keeps_edge_host_src_api_directory_phux_project_and_link() {
    let dest = start("edge");
    let archive_dir = tempfile::tempdir().expect("archive tempdir");
    let archive = archive_dir.path().join("edge.json");
    let session = serde_json::json!({
        "name": "api",
        "host": "edge",
        "cwd": "/src/api",
        "project": "phux",
        "project_link": "platform",
        "windows": []
    });
    let document = serde_json::json!({ "schema_version": 2, "sessions": [session] });
    std::fs::write(&archive, document.to_string()).expect("write archive");
    let socket = dest.socket_text();
    let archive_arg = archive.to_str().expect("utf-8 archive");

    let plan = ok(&["archive", "import", "--plan", archive_arg], None);
    assert!(
        plan.contains("api host=edge directory=/src/api project=phux"),
        "plan must print the archived organization: {plan}"
    );
    import(&archive, &socket, "api", None);
    // `--json` prints the same summary document, not prose lines around it.
    let again = ok(
        &[
            "archive",
            "import",
            archive_arg,
            "--socket",
            &socket,
            "--json",
        ],
        None,
    );
    let again: Value = serde_json::from_str(&again).expect("import --json summary");
    assert_eq!(
        again["skipped_existing"],
        serde_json::json!(["api"]),
        "{again}"
    );

    assert_attrs(
        &socket,
        "api",
        &[
            ("host", "edge"),
            ("directory", "/src/api"),
            ("project", "phux"),
            ("project.link", "platform"),
        ],
    );
    let saved = export(&socket, &archive_dir.path().join("resaved.json"), None);
    let resaved = archived(&saved, "api");
    for key in ["host", "cwd", "project", "project_link"] {
        assert_eq!(resaved[key], session[key], "{key} was not kept: {resaved}");
    }
}

#[test]
#[ignore = "spawns real phux servers; run explicitly when validating workspace archives."]
fn archive_export_reconciles_a_dead_layout_leaf_and_a_headless_spawn() {
    // One session only, so the headless spawn can join nothing else; its
    // seed pane is always `@1`.
    let source = start("reconcile-repro");
    let dest = start("seed");
    let archive_dir = tempfile::tempdir().expect("archive tempdir");
    let source_archive = archive_dir.path().join("reconcile-source.json");
    let source_socket = source.socket_text();
    let dest_socket = dest.socket_text();

    // A placed pane, then killed: a dead layout leaf.
    let placed = ok(
        &[
            "spawn",
            "--socket",
            &source_socket,
            "--target",
            "@1",
            "--split",
            "vertical",
            "--json",
            "--",
            "sleep",
            "30",
        ],
        None,
    );
    let placed: Value = serde_json::from_str(&placed).expect("spawn --json");
    let placed_id = placed["terminal_id"]
        .as_u64()
        .expect("spawn --json names the placed pane");
    kill_and_wait_absent(&source_socket, &format!("@{placed_id}"));

    // A headless spawn joins the session but never touches its layout.
    ok(
        &["spawn", "--socket", &source_socket, "--", "sleep", "30"],
        None,
    );

    let path_arg = source_archive.to_str().expect("utf-8 archive");
    let (code, stdout, stderr) = run(&[
        "archive",
        "export",
        "--socket",
        &source_socket,
        "--output",
        path_arg,
    ]);
    assert_eq!(code, 0, "archive export failed: {stderr}");
    assert!(stdout.is_empty());
    assert!(
        stderr.contains("reconcile-repro") && stderr.contains("absent from its stored layout"),
        "save must warn about the unplaced headless pane naming the session: {stderr}"
    );

    let saved: Value =
        serde_json::from_slice(&std::fs::read(&source_archive).expect("read saved archive"))
            .expect("saved archive JSON");
    let windows = session_windows(&saved, "reconcile-repro");
    assert_eq!(
        total_panes(windows),
        2,
        "archive must hold exactly the seed pane and the headless spawn — the dead leaf \
         dropped, the headless pane not lost: {windows:?}"
    );
    let (unplaced, seeded): (Vec<_>, Vec<_>) = windows
        .iter()
        .partition(|window| window["name"] == "unplaced");
    assert!(
        unplaced.len() == 1 && seeded.len() == 1,
        "the headless pane must land in a synthesized unplaced window: {windows:?}"
    );
    for window in [unplaced[0], seeded[0]] {
        assert_eq!(
            window["panes"].as_array().expect("panes array").len(),
            1,
            "unplaced holds the one pane the layout never named; the seed's split \
             collapses after the dead leaf is pruned: {window}"
        );
    }

    import_and_restore(&source_archive, &dest_socket, "reconcile-repro", None);
    let resaved = export(
        &dest_socket,
        &archive_dir.path().join("reconcile-dest.json"),
        None,
    );
    let resaved_windows = session_windows(&resaved, "reconcile-repro");
    assert_eq!(
        total_panes(resaved_windows),
        2,
        "the restored session must carry exactly two live panes, matching the source: \
         {resaved_windows:?}"
    );
}
