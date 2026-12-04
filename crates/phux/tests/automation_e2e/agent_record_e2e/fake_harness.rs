/// A harness no Rust names, defined by data alone: a detection manifest in
/// the config directory's `agent-rules/` and an integration template in an
/// enabled plugin. Nothing below is known to the binary in advance.
const FAKE_MANIFEST: &str = r#"
kind = "fakeharness"
binaries = ["fakeharness"]

[identity]
family = "fake_harness"
label = "Fake Harness"

[[rules]]
id = "fake-asks"
state = "blocked"
region = "viewport"
match = { contains = "fake harness asks" }
"#;

const FAKE_TEMPLATE: &str = r#"
id = "fakeharness"
display_name = "Fake Harness"
kind = "terminal-agent"

[agent_identity]
name = "fakeharness"
kind = "fakeharness"

[launch]
command = ["fakeharness"]
required_executables = ["fakeharness"]
"#;

const FAKE_PLUGIN: &str = r#"
id = "test.fake-harness"
name = "Fake harness"
version = "0.1.0"
min_phux_version = "0.0.2"
"#;

/// The config directory (`XDG_CONFIG_HOME`) holding the fake's manifest,
/// plugin and template, and the `bin/` holding its executable.
fn write_fake_harness(root: &std::path::Path) -> (PathBuf, PathBuf) {
    let config = root.join("config");
    let phux = config.join("phux");
    let plugin = root.join("plugin");
    let bin = root.join("bin");
    for dir in [phux.join("agent-rules"), plugin.join("integrations"), bin.clone()] {
        std::fs::create_dir_all(dir).expect("create fake harness dirs");
    }
    std::fs::write(phux.join("agent-rules/fakeharness.toml"), FAKE_MANIFEST).expect("manifest");
    std::fs::write(plugin.join("phux-plugin.toml"), FAKE_PLUGIN).expect("plugin");
    std::fs::write(plugin.join("integrations/fakeharness.toml"), FAKE_TEMPLATE).expect("template");
    std::fs::write(
        phux.join("config.toml"),
        format!(
            "[[plugins]]\nmanifest = {:?}\n",
            plugin.join("phux-plugin.toml").display().to_string()
        ),
    )
    .expect("config");
    let fake = bin.join("fakeharness");
    crate::common::write_executable(
        &fake,
        "#!/bin/sh\nprintf '\\033[2J\\033[H'\necho 'the fake harness asks: proceed?'\nsleep 120\n",
    );
    (config, fake)
}

#[test]
#[ignore = "spawns a real phux server; starves in the full parallel pool. Run via `just e2e`."]
fn a_harness_defined_only_by_templates_is_listed_detected_named_and_reported() {
    let root = tempfile::tempdir().expect("create temp root");
    let (config, fake) = write_fake_harness(root.path());
    let bin = fake.parent().expect("bin dir");
    let path = std::env::join_paths(
        std::iter::once(bin.to_path_buf())
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())),
    )
    .expect("join PATH");

    // Launch listing: the template is launchable and names its kind.
    let listed = common::Out::of(
        common::phux_cmd(crate::runner::phux_bin())
            .args(["launch", "--list", "--json"])
            .env("XDG_CONFIG_HOME", &config)
            .env("PATH", &path),
    )
    .ok();
    let listed: serde_json::Value = serde_json::from_str(&listed).expect("launch list JSON");
    let item = listed["integrations"]
        .as_array()
        .expect("integrations")
        .iter()
        .find(|item| item["integration"] == "fakeharness")
        .unwrap_or_else(|| panic!("fakeharness is launchable: {listed}"));
    assert_eq!(item["display_name"], "Fake Harness");
    assert_eq!(item["agent_kind"], "fakeharness");

    // Detection: the server identifies the program by its manifest's binary
    // and derives state from its rule.
    let server = ServerGuard::builder("agent")
        .env("XDG_CONFIG_HOME", &config)
        .env("PHUX_AGENT_STARTUP_GRACE_MS", TEST_STARTUP_GRACE_MS)
        .start();
    let show = |target: &str| -> serde_json::Value {
        let out = server.run_with_env(
            &["agent", "show", target, "--json"],
            &[("XDG_CONFIG_HOME", config.as_path())],
        );
        serde_json::from_str(&out).unwrap_or_else(|err| panic!("agent show JSON ({err}): {out}"))
    };
    let first = format!("@{}", server.spawn_pane(&fake));
    let second = format!("@{}", server.spawn_pane(&fake));
    let mut names = Vec::new();
    for target in [&first, &second] {
        let json = crate::common::await_value(
            &format!("{target} detected as blocked"),
            DETECT_DEADLINE,
            || show(target),
            |json| json["agents"][0]["state"] == "blocked",
        );
        let agent = &json["agents"][0];
        assert_eq!(agent["sources"][0]["kind"], "agent_record", "{json}");
        // JSON identity: the manifest's family, not `declared`.
        assert_eq!(agent["agent"]["id"], "fakeharness", "{json}");
        assert_eq!(agent["agent"]["kind"], "fake_harness", "{json}");
        names.push(agent["agent"]["label"].as_str().unwrap_or_default().to_owned());
    }
    // Naming: each pane of the kind holds its own server-unique name.
    names.sort();
    assert_eq!(names, ["fakeharness", "fakeharness-2"]);
}
