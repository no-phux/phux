fn await_title(server: &ServerGuard, target: &str, prefix: &str) -> String {
    let end = Instant::now() + DETECT_DEADLINE;
    loop {
        let shot = server.run_with_env(&["snapshot", target, "--json"], &[]);
        let screen: serde_json::Value = serde_json::from_str(&shot).expect("snapshot JSON");
        if let Some(title) = screen["title"].as_str().filter(|t| t.starts_with(prefix)) {
            return title.to_owned();
        }
        assert!(Instant::now() < end, "title never began {prefix:?}: {screen}");
        std::thread::sleep(RECORD_POLL);
    }
}

/// The detector's first occupant record for `target` (`@N`).
fn await_occupant(server: &ServerGuard, target: &str) -> phux_client::agent_meta::PaneOccupantRecord {
    let pane = phux_protocol::ids::ResourceId::local(target[1..].parse().expect("pane id"));
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime");
    crate::common::await_value(
        "the pane's occupant record",
        DETECT_DEADLINE,
        || rt.block_on(phux_client::agent_meta::read_pane_occupant(&server.socket, &pane)),
        Option::is_some,
    )
    .expect("an occupant record")
}

/// Wait until `file` holds `lines` lines and return it.
fn await_lines(file: &std::path::Path, lines: usize) -> String {
    crate::common::await_value(
        &format!("{lines} lines in {}", file.display()),
        DETECT_DEADLINE,
        || std::fs::read_to_string(file).unwrap_or_default(),
        |text| text.lines().count() >= lines,
    )
}

#[test]
#[ignore = "spawns a real phux server; starves in the full parallel pool. Run via `just e2e`."]
fn pick_prints_the_answered_item_and_escape_cancels() {
    let home = tempfile::tempdir().expect("create temp dir");
    let out = home.path().join("picked.txt");
    let script = home.path().join("picker");
    let phux = crate::runner::phux_bin();
    let out_path = out.display();
    common::write_executable(
        &script,
        format!(
            "#!/bin/sh\nprintf 'alpha\\nbeta\\n' | '{phux}' pick --prompt Which > '{out_path}'\n\
             echo \"exit=$?\" >> '{out_path}'\n\
             '{phux}' pick --prompt Again gamma >> '{out_path}'\n\
             echo \"exit=$?\" >> '{out_path}'\nsleep 120\n"
        ),
    );
    let server = ServerGuard::start("pick");
    let target = format!("@{}", server.spawn_pane(&script));

    let title = await_title(&server, &target, "phux-ask[pick-");
    let marker = phux_client_core::ask::parse_ask_title(&title).expect("a phux-ask title");
    assert_eq!(marker.question, "Which");
    assert_eq!(marker.suggestions, ["alpha", "beta"]);
    server.agent(&["answer", &target, "--id", &marker.id, "--choice", "2"]);
    assert_eq!(await_lines(&out, 2), "beta\nexit=0\n");

    // The second pick is a new ask; the first one's title is gone.
    let again = await_title(&server, &target, "phux-ask[pick-");
    assert!(again.contains(":Again?s=gamma"), "{again}");
    server.success(&["send-keys", &target, "Escape"]);
    assert_eq!(await_lines(&out, 3), "beta\nexit=0\nexit=1\n");
}

#[test]
#[ignore = "spawns a real phux server; starves in the full parallel pool. Run via `just e2e`."]
fn a_phux_ask_question_is_answered_once() {
    let home = tempfile::tempdir().expect("create temp dir");
    let out = home.path().join("answers.txt");
    let script = home.path().join("asker");
    common::write_executable(&script, format!("#!/bin/sh\ncat > '{}'\n", out.display()));
    let server = ServerGuard::start("phux-ask");
    let target = format!("@{}", server.spawn_pane(&script));
    // A `#!/bin/sh` script as the pane's own process is a program waiting
    // on input, not the pane's shell: the answer still reaches it.
    let occupant = await_occupant(&server, &target);
    assert!(!occupant.is_pane_shell, "{occupant:?}");
    server.success(&[
        "ask", "--id", "q3", "--suggest", "Yes", "--suggest", "No", &target, "Deploy?",
    ]);
    let questions = || server.run_with_env(&["agent", "questions", &target], &[]);
    assert!(questions().contains("\"q3\""), "{}", questions());

    let choose = ["agent", "answer", "--id", "q3", "--choice", "2", &target];
    assert_ne!(
        server.run(&["agent", "answer", "--id", "q2", "--choice", "2", &target]).0,
        0,
    );
    assert_eq!(server.run(&choose).0, 0, "the open question is answered");
    assert!(!questions().contains("\"q3\""), "{}", questions());
    assert_ne!(server.run(&choose).0, 0, "an answered question is closed");
    assert_eq!(await_lines(&out, 1), "No\n", "one answer, typed once");
}

#[test]
#[ignore = "spawns a real phux server; starves in the full parallel pool. Run via `just e2e`."]
fn an_answer_to_a_shell_whose_asker_is_gone_is_never_typed() {
    let server = ServerGuard::start("ask-gone");
    let target = format!("@{}", server.spawn_pane(std::path::Path::new("/bin/sh")));
    assert!(await_occupant(&server, &target).is_pane_shell, "an interactive sh");
    server.success(&["ask", "--id", "q1", "--suggest", "Yes", &target, "Deploy?"]);
    let (code, _, stderr) = server.run(&["agent", "answer", "--id", "q1", "--choice", "1", &target]);
    assert_ne!(code, 0, "refused");
    assert!(stderr.contains("question was closed"), "{stderr}");
    let questions = server.run_with_env(&["agent", "questions", &target], &[]);
    assert!(!questions.contains("\"q1\""), "the dead question is withdrawn: {questions}");
    let shot = server.run_with_env(&["snapshot", &target], &[]);
    assert!(!shot.contains("Yes"), "nothing typed: {shot}");
}

#[test]
#[ignore = "spawns a real phux server; starves in the full parallel pool. Run via `just e2e`."]
fn ask_dot_is_the_callers_own_pane_and_gets_an_answerable_id()
-> Result<(), Box<dyn std::error::Error>> {
    let home = tempfile::tempdir()?;
    let server = ServerGuard::start("ask-dot");
    // Two panes: only one can be focused, so `.` as "focused" misses one.
    for n in 0..2 {
        let out = home.path().join(format!("answer{n}.txt"));
        let script = home.path().join(format!("asker{n}"));
        common::write_executable(&script, format!("#!/bin/sh\ncat > '{}'\n", out.display()));
        let pane = server.spawn_pane(&script).to_string();
        let target = format!("@{pane}");
        await_occupant(&server, &target);
        let mut ask = server.cmd(&["ask", "--json", "--suggest", "Yes", ".", "Deploy?"]);
        let asked = common::Out::of(ask.env("PHUX_TERMINAL_ID", &pane)).json();
        assert_eq!(asked["terminal"], target.as_str(), "{asked}");
        let id = asked["id"].as_str().ok_or("ask --json has no id")?;
        assert!(!id.is_empty(), "{asked}");
        server.success(&["agent", "answer", "--id", id, "--choice", "1", &target]);
        assert_eq!(await_lines(&out, 1), "Yes\n");
    }
    Ok(())
}
