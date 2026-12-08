use super::*;

fn root() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir(dir.path().join("web")).expect("mkdir");
    dir
}

fn compile_text(text: &str, root: &Path) -> Result<WorkspaceArchive, String> {
    compile(
        Some(&parse(text)?),
        root,
        "demo",
        "demo",
        LaunchPreference::Terminal,
    )
}

#[test]
fn the_starter_recipe_compiles() {
    let dir = root();
    let archive = compile_text(STARTER, dir.path()).expect("starter compiles");
    let windows = &archive.sessions[0].windows;
    assert_eq!(windows.len(), 2);
    assert_eq!(windows[0].panes.len(), 2);
    assert!(windows[0].active && windows[0].panes[0].active);
}

#[test]
fn no_recipe_is_one_shell_at_the_root() {
    let dir = root();
    let canonical = dir.path().canonicalize().expect("canonical");
    let archive = compile(
        None,
        &canonical,
        "demo",
        "Friendly",
        LaunchPreference::Terminal,
    )
    .expect("default");
    let session = &archive.sessions[0];
    assert_eq!(session.name, "demo");
    assert_eq!(session.cwd, None);
    assert_eq!(session.project.as_deref(), Some("Friendly"));
    assert_eq!(session.windows.len(), 1);
    let pane = &session.windows[0].panes[0];
    assert!(pane.active && pane.command.is_none());
    assert_eq!(pane.cwd.as_deref(), Some(canonical.to_str().expect("utf8")));
}

#[test]
fn splits_build_the_tree_and_focus_and_env_layer() {
    let dir = root();
    let archive = compile_text(
        r#"
        env = { A = "recipe", B = "recipe" }
        focus = "main.agent"
        [[tabs]]
        id = "main"
        env = { B = "tab" }
        panes = [
          { id = "editor", command = ["nvim"], exec = true },
          { id = "agent", command = ["claude"], cwd = "web", env = { C = "pane" },
            split = { target = "editor", direction = "right", ratio = 0.6 } },
          { split = { target = "agent", direction = "down" } },
        ]
        "#,
        dir.path(),
    )
    .expect("compiles");
    let window = &archive.sessions[0].windows[0];
    assert_eq!(window.name, "main");
    assert!(window.active);
    assert!(!window.panes[0].active && window.panes[1].active);
    assert_eq!(
        window.panes[0].command.as_deref(),
        Some(&["nvim".to_owned()][..])
    );
    let agent = window.panes[1].command.as_ref().expect("command");
    assert_eq!(
        &agent[..4],
        ["/bin/sh", "-c", WRAPPER_SCRIPT, WRAPPER_ARGV0]
    );
    assert_eq!(agent[4], "claude");
    assert!(
        window.panes[1]
            .cwd
            .as_deref()
            .is_some_and(|cwd| cwd.ends_with("/web"))
    );
    assert_eq!(window.panes[1].env["A"], "recipe");
    assert_eq!(window.panes[1].env["B"], "tab");
    assert_eq!(window.panes[1].env["C"], "pane");
    let Some(WorkspaceLayoutNode::Split {
        dir,
        ratio,
        left,
        right,
    }) = &window.layout
    else {
        panic!("expected a split root, got {:?}", window.layout);
    };
    assert_eq!(*dir, WorkspaceSplitDir::Horizontal);
    assert!((ratio - 0.6).abs() < f32::EPSILON);
    assert!(matches!(**left, WorkspaceLayoutNode::Pane { pane: 0 }));
    assert!(matches!(
        **right,
        WorkspaceLayoutNode::Split {
            dir: WorkspaceSplitDir::Vertical,
            ..
        }
    ));
}

#[test]
fn invalid_recipes_are_refused_before_anything_runs() {
    let dir = root();
    for text in [
        "bogus = 1",
        "[[tabs]]\npanes = [{ split = { target = \"x\", direction = \"right\" } }]",
        "[[tabs]]\npanes = [{}, {}]",
        "[[tabs]]\npanes = [{}, { split = { target = \"nope\", direction = \"down\" } }]",
        "[[tabs]]\npanes = [{ id = \"a\" }, { split = { target = \"a\", direction = \"down\", ratio = 1.0 } }]",
        "env = { PHUX_SOCKET = \"/x\" }",
        "focus = \"nowhere.pane\"",
        "[[tabs]]\ncwd = \"missing\"",
        "[[tabs]]\npanes = [{ command = [] }]",
        "[[tabs]]\npanes = [{ exec = true }]",
        "[[tabs]]\nid = \"bad id\"",
        "[[tabs]]\npanes = [{ integration = \"omp\", command = [\"omp\"] }]",
        "[[tabs]]\npanes = [{ integration = \"omp\", exec = true }]",
        "[[tabs]]\nid = \"a\"\n[[tabs]]\nid = \"a\"",
        "[[tabs]]\npanes = [{ split = { target = \"x\", direction = \"right\" } }]\n[[windows]]",
    ] {
        let refusal = compile_text(text, dir.path()).expect_err(text);
        assert!(
            !refusal.contains("window ") && !refusal.contains("WINDOW"),
            "{refusal}"
        );
    }
}

/// `[[windows]]`, the older spelling, builds the same session as
/// `[[tabs]]`; a recipe that uses both is refused.
#[test]
fn older_windows_spelling_compiles_the_same_and_both_are_refused() {
    let dir = root();
    let plan = |text: &str| format!("{:?}", compile_text(text, dir.path()).expect(text));
    let tabs = STARTER.replace("[[windows]]", "[[tabs]]");
    assert_eq!(plan(&tabs.replace("[[tabs]]", "[[windows]]")), plan(&tabs));
    let both = "[[tabs]]\nname = \"a\"\n[[windows]]\nname = \"b\"";
    assert_eq!(
        compile_text(both, dir.path()).expect_err("both"),
        "use [[tabs]] or [[windows]], not both"
    );
    let refusal = compile_text("[[windows]]\npanes = [{}, {}]", dir.path()).expect_err("split");
    assert!(refusal.starts_with("tab 1 pane 2: "), "{refusal}");
}

#[test]
fn native_preference_never_reinterprets_a_raw_terminal_command() {
    let dir = root();
    let recipe = parse(
        "[[tabs]]\npanes = [{ command = [\"omp\", \"--resume\", \"saved-session\"], exec = true }]",
    )
    .expect("recipe");
    let archive = compile(
        Some(&recipe),
        dir.path(),
        "demo",
        "demo",
        LaunchPreference::Native,
    )
    .expect("compile");
    let pane = &archive.sessions[0].windows[0].panes[0];
    assert_eq!(
        pane.command.as_deref(),
        Some(
            [
                "omp".to_owned(),
                "--resume".to_owned(),
                "saved-session".to_owned()
            ]
            .as_slice()
        )
    );
    assert!(pane.native_launch.is_none());
}
