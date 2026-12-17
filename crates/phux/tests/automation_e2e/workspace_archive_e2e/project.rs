use super::*;

#[test]
#[ignore = "spawns real phux servers; run explicitly when validating project sessions."]
fn project_open_keeps_canonical_checkout_identity_and_archive_attributes() {
    let server = start("seed");
    let dest = start("destination");
    let socket = server.socket_text();
    let root = tempfile::tempdir().expect("project tempdir");
    let checkout = |parent: &str, basename: &str| {
        let path = root.path().join(parent).join(basename);
        std::fs::create_dir_all(&path).expect("checkout directory");
        let status = Command::new("git")
            .args(["init", "-q"])
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .current_dir(&path)
            .status()
            .expect("git init");
        assert!(status.success());
        path.canonicalize()
            .expect("canonical checkout")
            .to_str()
            .expect("utf-8 path")
            .to_owned()
    };
    let first = checkout("one", "same");
    let collision = checkout("two", "same");
    let other = checkout("three", "other");
    let config = common::isolated_xdg().config.join("phux");
    std::fs::create_dir_all(&config).expect("config directory");
    std::fs::write(
        config.join("config.toml"),
        format!("[[projects]]\nname = \"Friendly\"\npath = {first:?}\n"),
    )
    .expect("project catalog");
    let project_open =
        |target: &str| run(&["project", "open", target, "--json", "--socket", &socket]);
    // The server's preexisting "seed" session has no directory attribute.
    // Neither its pane cwd nor a matching basename is sufficient to adopt it.
    let (code, stdout, stderr) = project_open(&checkout("four", "seed"));
    assert_ne!(code, 0, "untagged session must be refused: {stdout}");
    assert!(stderr.contains("no checkout directory"), "{stderr}");

    let (code, stdout, stderr) = project_open("Friendly");
    assert_eq!(code, 0, "first project open: {stderr}");
    let opened: Value = serde_json::from_str(&stdout).expect("open JSON");
    assert_eq!(opened["created"], true);
    assert_eq!(opened["project"], "Friendly");
    assert_attrs(
        &socket,
        "same",
        &[("directory", &first), ("project", "same")],
    );

    let (code, stdout, stderr) = project_open(&first);
    assert_eq!(code, 0, "reentry: {stderr}");
    let reentry: Value = serde_json::from_str(&stdout).expect("reentry JSON");
    assert_eq!(reentry["created"], false);
    let (code, stdout, stderr) = project_open(&collision);
    assert_ne!(code, 0, "colliding repo must be refused: {stdout}");
    assert!(stdout.is_empty());
    assert!(
        stderr.contains(&first) && stderr.contains(&collision),
        "{stderr}"
    );
    assert_attrs(&socket, "same", &[("directory", &first)]);

    let (code, _, stderr) = project_open(&other);
    assert_eq!(code, 0, "second distinct project: {stderr}");
    assert_attrs(
        &socket,
        "other",
        &[("directory", &other), ("project", "other")],
    );

    let saved = export(&socket, &root.path().join("projects.json"), None);
    for (name, path) in [("same", &first), ("other", &other)] {
        let row = archived(&saved, name);
        assert_eq!(row["cwd"], path.as_str());
        assert_eq!(row["project"], name);
    }
    let dest_socket = dest.socket_text();
    let archive = root.path().join("projects.json");
    let archive = archive.to_str().expect("utf-8 archive");
    ok(
        &["archive", "import", archive, "--socket", &dest_socket],
        None,
    );
    assert_attrs(
        &dest_socket,
        "same",
        &[("directory", &first), ("project", "same")],
    );
    assert_attrs(
        &dest_socket,
        "other",
        &[("directory", &other), ("project", "other")],
    );
}

/// A repository recipe cannot run in JSON mode until its exact bytes have
/// been approved, but changing it after the session exists never reruns it.
#[test]
#[ignore = "spawns a real phux server; run explicitly when validating project recipes."]
fn project_open_requires_trust_only_on_first_creation() {
    let server = start("seed");
    let root = tempfile::tempdir().expect("project tempdir");
    let project = root.path().join("trusted");
    std::fs::create_dir_all(project.join(".phux")).expect("recipe directory");
    let recipe = project.join(".phux/project.toml");
    std::fs::write(&recipe, "[[tabs]]\nname = \"shell\"\n").expect("recipe");
    let path = project.to_str().expect("utf-8 project");
    let socket = server.socket_text();
    let open = || run(&["project", "open", path, "--json", "--socket", &socket]);
    let (code, stdout, stderr) = open();
    assert_ne!(code, 0, "untrusted recipe must refuse: {stdout}");
    assert!(stderr.contains("not trusted"), "{stderr}");
    ok(&["project", "trust", path], None);
    let (code, stdout, stderr) = open();
    assert_eq!(code, 0, "trusted recipe open: {stderr}");
    let first: Value = serde_json::from_str(&stdout).expect("open JSON");
    assert_eq!(first["created"], true);
    let first_id = first["terminal_id"].as_u64().expect("first terminal");
    std::fs::write(&recipe, "[[tabs]]\nname = \"changed\"\n").expect("change recipe");
    kill_and_wait_absent(&socket, &format!("@{first_id}"));
    let (code, stdout, stderr) = open();
    assert_eq!(
        code, 0,
        "reentry seeds shell without rerunning recipe: {stderr}"
    );
    let reopened: Value = serde_json::from_str(&stdout).expect("open JSON");
    assert_eq!(reopened["created"], false);
    assert_ne!(reopened["terminal_id"], first["terminal_id"]);
    let canonical = project.canonicalize().expect("canonical project");
    assert_attrs(
        &socket,
        "trusted",
        &[("directory", canonical.to_str().expect("utf-8 path"))],
    );
    let reopened_id = u32::try_from(reopened["terminal_id"].as_u64().expect("terminal"))
        .expect("local terminal id");
    assert!(arranged_terminal(&socket, "trusted", reopened_id));
}

/// A trusted recipe's command panes start while the session is built, on
/// the explicit create path: neither an exec nor a wrapped command waits for
/// `phux relaunch --approve-raw`.
#[test]
#[ignore = "spawns a real phux server; run explicitly when validating project recipes."]
fn project_open_launches_trusted_recipe_command_panes() {
    let server = start("seed");
    let socket = server.socket_text();
    let root = tempfile::tempdir().expect("project tempdir");
    let project = root.path().join("commands");
    std::fs::create_dir_all(project.join(".phux")).expect("recipe directory");
    let tag = std::process::id();
    let wrapped = format!("PROJECT_CMD_WRAPPED_{tag}");
    let raw = format!("PROJECT_CMD_RAW_{tag}");
    std::fs::write(
        project.join(".phux/project.toml"),
        format!(
            "[[tabs]]\nname = \"commands\"\npanes = [\n  \
             {{ id = \"wrapped\", command = [\"sh\", \"-c\", \"echo {wrapped}; sleep 30\"] }},\n  \
             {{ id = \"raw\", command = [\"sh\", \"-c\", \"echo {raw}; sleep 30\"], exec = true, \
             split = {{ target = \"wrapped\", direction = \"right\" }} }},\n]\n"
        ),
    )
    .expect("recipe");
    let path = project.to_str().expect("utf-8 project");
    ok(&["project", "trust", path], None);
    let (code, stdout, stderr) = run(&["project", "open", path, "--json", "--socket", &socket]);
    assert_eq!(
        code, 0,
        "trusted recipe open must start its command panes: {stdout} {stderr}"
    );
    let opened: Value = serde_json::from_str(&stdout).expect("open JSON");
    assert_eq!(opened["created"], true);
    let first_id = opened["terminal_id"]
        .as_u64()
        .expect("open JSON names the first terminal");
    let mut live = live_terminals(&socket, "commands");
    live.sort_unstable();
    assert_eq!(live.len(), 2, "both recipe panes must be live: {live:?}");
    assert_eq!(live[0], u32::try_from(first_id).expect("local terminal id"));
    for (id, marker) in [(live[0], &wrapped), (live[1], &raw)] {
        let (code, stderr) =
            wait_until(&socket, &format!("@{id}"), marker, AGENT_PAINT_BUDGET_SECS);
        assert_eq!(code, 0, "@{id} never painted {marker}: {stderr}");
        let snapshot = ok(
            &["snapshot", "--json", "--socket", &socket, &format!("@{id}")],
            None,
        );
        assert!(snapshot.contains(marker), "@{id} lost {marker}: {snapshot}");
    }
}

#[test]
#[ignore = "spawns real phux servers; run explicitly when validating project recipes."]
fn project_recipe_first_pane_cwd_survives_archive_roundtrip() {
    let source = start("seed");
    let dest = start("destination");
    let root = tempfile::tempdir().expect("project tempdir");
    let checkout = root.path().join("site");
    std::fs::create_dir_all(checkout.join(".phux")).expect("recipe directory");
    std::fs::create_dir(checkout.join("web")).expect("web directory");
    std::fs::write(
        checkout.join(".phux/project.toml"),
        "focus = \"site.web\"\n[[tabs]]\nid = \"site\"\n\
         panes = [{ id = \"web\", cwd = \"web\" }]\n",
    )
    .expect("recipe");
    let canonical = checkout.canonicalize().expect("canonical checkout");
    let root_path = canonical.to_str().expect("utf-8 root");
    let web_path = canonical.join("web");
    let web_path = web_path.to_str().expect("utf-8 web");
    ok(&["project", "trust", root_path], None);
    let source_socket = source.socket_text();
    ok(
        &[
            "project",
            "open",
            root_path,
            "--json",
            "--socket",
            &source_socket,
        ],
        None,
    );
    assert_attrs(&source_socket, "site", &[("directory", root_path)]);

    let archive = root.path().join("site.json");
    let saved = export(&source_socket, &archive, None);
    let site = archived(&saved, "site");
    assert_eq!(site["cwd"], root_path, "session identity is checkout root");
    assert_eq!(site["windows"][0]["panes"][0]["cwd"], web_path);

    let dest_socket = dest.socket_text();
    import_and_restore(&archive, &dest_socket, "site", None);
    assert_attrs(&dest_socket, "site", &[("directory", root_path)]);
    let restored = export(&dest_socket, &root.path().join("resaved.json"), None);
    let site = archived(&restored, "site");
    assert_eq!(site["cwd"], root_path);
    assert_eq!(site["windows"][0]["panes"][0]["cwd"], web_path);
}

#[test]
#[ignore = "spawns a real phux server; run explicitly when validating project concurrency."]
fn concurrent_project_opens_share_the_same_shell() {
    let server = start("seed");
    let dir = tempfile::tempdir().expect("project tempdir");
    let project = dir.path().join("concurrent");
    std::fs::create_dir(&project).expect("checkout directory");
    let canonical = project.canonicalize().expect("canonical checkout");
    let path = canonical.to_str().expect("utf-8 path");
    let socket = server.socket_text();
    let first = parallel_project_opens(&socket, path, 6);
    assert_eq!(
        first
            .iter()
            .filter(|value| value["created"] == true)
            .count(),
        1
    );
    let first_id = first[0]["terminal_id"].as_u64().expect("terminal id");
    assert!(first.iter().all(|value| value["terminal_id"] == first_id));
    assert_eq!(
        live_terminals(&socket, "concurrent"),
        vec![u32::try_from(first_id).expect("local id")]
    );
    kill_and_wait_absent(&socket, &format!("@{first_id}"));
    let second = parallel_project_opens(&socket, path, 6);
    let second_id = second[0]["terminal_id"].as_u64().expect("terminal id");
    assert_ne!(second_id, first_id);
    assert!(
        second
            .iter()
            .all(|value| value["created"] == false && value["terminal_id"] == second_id)
    );
    assert_eq!(
        live_terminals(&socket, "concurrent"),
        vec![u32::try_from(second_id).expect("local id")]
    );
}

fn parallel_project_opens(socket: &str, path: &str, count: usize) -> Vec<Value> {
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(count));
    std::thread::scope(|scope| {
        #[allow(
            clippy::needless_collect,
            reason = "all threads must start before any join reaches the barrier"
        )]
        let handles: Vec<_> = (0..count)
            .map(|_| {
                let barrier = std::sync::Arc::clone(&barrier);
                scope.spawn(move || {
                    let state = tempfile::tempdir().expect("independent state directory");
                    barrier.wait();
                    let (code, stdout, stderr) = output(
                        common::phux_cmd(crate::runner::phux_bin())
                            .env("XDG_STATE_HOME", state.path())
                            .args(["project", "open", path, "--json", "--socket", socket]),
                    );
                    assert_eq!(code, 0, "concurrent open: {stdout} {stderr}");
                    serde_json::from_str::<Value>(&stdout).expect("open JSON")
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().expect("open thread"))
            .collect()
    })
}
