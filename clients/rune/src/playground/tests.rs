use super::*;

#[test]
fn a_declared_kind_outranks_the_name() {
    assert_eq!(species(Some("claude-code"), "Gemini"), &CLAUDE);
    assert_eq!(species(Some("codex"), "x"), &CODEX);
    assert_eq!(species(Some("opencode"), "x"), &OPENCODE);
    assert_eq!(species(Some("gemini-cli"), "x"), &GEMINI);
    assert_eq!(species(None, "Gemini"), &GEMINI);
    assert_eq!(species(Some("unknown"), "Claude"), &CLAUDE);
    assert_eq!(species(None, "build"), &OTHER);
}
