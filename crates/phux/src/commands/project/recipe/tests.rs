use super::*;

type Tested = Result<(), Box<dyn std::error::Error>>;

fn root() -> std::io::Result<tempfile::TempDir> {
    let dir = tempfile::tempdir()?;
    std::fs::create_dir(dir.path().join("web"))?;
    Ok(dir)
}

fn compile_text(text: &str, root: &Path) -> Result<Vec<TabPlan>, String> {
    compile(Some(&parse(text)?), root)
}

#[test]
fn the_starter_recipe_compiles() -> Tested {
    let dir = root()?;
    let tabs = compile_text(STARTER, dir.path())?;
    assert_eq!(tabs.len(), 2);
    assert_eq!(tabs[0].panes.len(), 2);
    Ok(())
}

#[test]
fn no_recipe_is_one_shell_at_the_root() -> Tested {
    let dir = root()?;
    let canonical = dir.path().canonicalize()?;
    let tabs = compile(None, &canonical)?;
    assert_eq!(tabs.len(), 1);
    let pane = &tabs[0].panes[0];
    assert_eq!(pane.what, What::Program(None));
    assert_eq!(pane.cwd, canonical);
    Ok(())
}

#[test]
fn splits_build_the_tree_and_env_layers() -> Tested {
    let dir = root()?;
    let tabs = compile_text(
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
    )?;
    let tab = &tabs[0];
    assert_eq!(tab.name, "main");
    let program = |pane: usize| match &tab.panes[pane].what {
        What::Program(argv) => argv.clone().unwrap_or_default(),
        other => panic!("{other:?}"),
    };
    assert_eq!(program(0), ["nvim"]);
    let agent = program(1);
    assert_eq!(
        &agent[..4],
        ["/bin/sh", "-c", WRAPPER_SCRIPT, WRAPPER_ARGV0]
    );
    assert_eq!(agent[4], "claude");
    assert!(tab.panes[1].cwd.ends_with("web"));
    let env = &tab.panes[1].env;
    assert_eq!([&env["A"], &env["B"], &env["C"]], ["recipe", "tab", "pane"]);
    let below = LayoutNode::split(
        Axis::Column,
        Share::HALF,
        LayoutNode::Leaf(1),
        LayoutNode::Leaf(2),
    );
    let whole = LayoutNode::split(Axis::Row, share(0.6), LayoutNode::Leaf(0), below);
    assert_eq!(tab.layout, whole);
    Ok(())
}

/// A terminal is only one kind of block.
#[test]
fn a_pane_may_be_any_block() -> Tested {
    let dir = root()?;
    let text = "[[tabs]]\npanes = [{ block = \"page\", options = { url = \"http://a/\" } }]";
    let tabs = compile_text(text, dir.path())?;
    let options = Some(serde_json::json!({ "url": "http://a/" }));
    let flavor = "page".to_owned();
    assert_eq!(tabs[0].panes[0].what, What::Block { flavor, options });
    Ok(())
}

#[test]
fn invalid_recipes_are_refused_before_anything_runs() -> Tested {
    let dir = root()?;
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
        "[[tabs]]\npanes = [{ block = \"page\", command = [\"a\"] }]",
        "[[tabs]]\npanes = [{ options = { a = 1 } }]",
        "[[tabs]]\nid = \"a\"\n[[tabs]]\nid = \"a\"",
        "[[tabs]]\npanes = [{ split = { target = \"x\", direction = \"right\" } }]\n[[windows]]",
    ] {
        let refusal = compile_text(text, dir.path()).expect_err(text);
        assert!(
            !refusal.contains("window ") && !refusal.contains("WINDOW"),
            "{refusal}"
        );
    }
    Ok(())
}

/// `[[windows]]`, the older spelling, builds the same session as
/// `[[tabs]]`; a recipe that uses both is refused.
#[test]
fn older_windows_spelling_compiles_the_same_and_both_are_refused() -> Tested {
    let dir = root()?;
    let plan = |text: &str| compile_text(text, dir.path()).map(|tabs| format!("{tabs:?}"));
    let tabs = STARTER.replace("[[windows]]", "[[tabs]]");
    assert_eq!(
        plan(&tabs.replace("[[tabs]]", "[[windows]]"))?,
        plan(&tabs)?
    );
    let both = "[[tabs]]\nname = \"a\"\n[[windows]]\nname = \"b\"";
    assert_eq!(
        compile_text(both, dir.path()).expect_err("both"),
        "use [[tabs]] or [[windows]], not both"
    );
    let refusal = compile_text("[[windows]]\npanes = [{}, {}]", dir.path()).expect_err("split");
    assert!(refusal.starts_with("tab 1 pane 2: "), "{refusal}");
    Ok(())
}
