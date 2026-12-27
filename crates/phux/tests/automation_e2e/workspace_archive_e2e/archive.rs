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
