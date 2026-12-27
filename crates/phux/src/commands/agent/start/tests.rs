
use super::*;

fn argv(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| (*w).to_owned()).collect()
}

#[test]
fn bound_names_are_addressable_names() {
    for name in ["build", "a", "rev-2", "with_underscore", &"x".repeat(32)] {
        assert!(is_addressable_name(name), "{name} must be addressable");
    }
    for name in ["", "Build", "2fast", "-lead", "has space", &"x".repeat(33)] {
        assert!(!is_addressable_name(name), "{name} must be refused");
    }
}

/// Env rides `env NAME=value` (a `VAR=v cmd` prefix is not valid fish);
/// control characters, bad env names, empty and oversized lines are refused.
#[test]
fn shell_line_quotes_every_word_and_refuses_what_quoting_cannot_contain() {
    let env = |key: &str, value: &str| BTreeMap::from([(key.to_owned(), value.to_owned())]);
    assert_eq!(
        shell_line(
            &argv(&["/abs/claude", "--resume", "abc-123"]),
            &env("PHUX_CLAUDE_SESSION_ID", "abc-123")
        ),
        Ok("env 'PHUX_CLAUDE_SESSION_ID=abc-123' '/abs/claude' '--resume' 'abc-123'".to_owned())
    );
    assert_eq!(
        shell_line(&argv(&["codex"]), &BTreeMap::new()),
        Ok("'codex'".to_owned())
    );
    assert_eq!(
        shell_line(&argv(&["claude", "--flag\nrm -rf /"]), &BTreeMap::new()),
        Err(ShellLineError::Control {
            index: 1,
            element: "--flag\nrm -rf /".to_owned(),
        })
    );
    assert!(shell_line(&argv(&["cl\u{0}aude"]), &BTreeMap::new()).is_err());
    assert_eq!(
        shell_line(&[], &BTreeMap::new()),
        Err(ShellLineError::Empty)
    );
    assert!(matches!(
        shell_line(
            &argv(&["claude", &"x".repeat(MAX_SHELL_LINE)]),
            &BTreeMap::new()
        ),
        Err(ShellLineError::TooLong { .. })
    ));
    assert_eq!(
        shell_line(&argv(&["claude"]), &env("NOT AN IDENT", "x")),
        Err(ShellLineError::EnvName("NOT AN IDENT".to_owned()))
    );
}

fn request<'a>(name: &'a str, kind: &'a str) -> StartRequest<'a> {
    StartRequest {
        name,
        kind,
        integration: None,
        timeout: None,
        no_wait: false,
        json: false,
        args: &[],
    }
}

/// A bad name is refused before the kind is resolved, and a kind with no
/// manifest is refused before anything is typed, naming a way forward.
#[test]
fn an_unmanifested_kind_is_refused_before_any_write() {
    let refusal = preflight(&request("Build Bot", "no-such-agent-kind"))
        .expect_err("a bad name must be refused");
    assert_eq!(refusal.err.code, codes::INVALID_AGENT_NAME);

    let refusal = preflight(&request("build", "no-such-agent-kind"))
        .expect_err("an unmanifested kind must be refused");
    assert_eq!(refusal.err.code, codes::UNSUPPORTED_AGENT_KIND);
    assert_eq!(refusal.exit, EXIT_USAGE);
    assert!(
        refusal.err.remedy.contains("--no-wait"),
        "the refusal must not be a dead end: {}",
        refusal.err.remedy
    );
}

/// An unclaimed `--kind CLAUDE` falls back to the integration id of the
/// canonical kind (`claude`), never the string as typed.
#[test]
fn an_unclaimed_kind_falls_back_to_the_canonical_kind_not_the_typed_one() {
    if agent_explain::resolve_kind("CLAUDE").as_deref() != Some("claude") {
        // No shipped manifest to canonicalize through (PHUX_AGENT_DETECT=0).
        return;
    }
    match preflight(&request("canonical-kind", "CLAUDE")) {
        Ok(plan) => {
            assert_eq!(plan.kind, "claude");
            assert!(
                !plan.integration_id.contains("CLAUDE"),
                "the resolved id must come from the canonical kind: {}",
                plan.integration_id
            );
        }
        Err(refusal) => assert!(
            !refusal.err.message.contains("CLAUDE"),
            "the refusal must name the canonical id, not the typed kind: {}",
            refusal.err.message
        ),
    }
}
