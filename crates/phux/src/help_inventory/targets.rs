//! What a target is: that the skill teaches each form, and no help one that
//! is refused.

use phux_protocol::v2::words::{Target, WordsError};

use super::{SKILL_REMEDY, all_long_help, root_long_help};
use crate::Cli;

/// The token the skill must use to teach the form `target` is.
///
/// An exhaustive match with **no wildcard arm**: a variant added to `Target`
/// fails to compile here, which is the point. A grammar the skill does not
/// teach is one an agent cannot type.
const fn taught_target_token(target: &Target) -> &'static str {
    match target {
        Target::Asker => "`self`",
        Target::Starter => "`starter`",
        Target::Beside(_) => "`right`",
        Target::Number(None, _) => "@N",
        Target::Number(Some(_), _) => "host/@N",
        Target::Key(..) => "`^key`",
        Target::Block(..) => "`%name`",
        Target::Tag(_) => "`#tag`",
        Target::Tab(..) => "`name:TAB`",
        Target::Named(_) => "`name`",
    }
}

/// Every form of a target is taught in the compiled skill, and the one that is
/// refused is named there: an agent that meets the refusal without a word on it
/// tries again.
#[test]
fn skill_teaches_every_form_of_a_target() {
    let skill = crate::skill::render(crate::skill::SkillScope::Quick);
    for probe in [
        "self",
        "starter",
        "right",
        "@7",
        "edge/@7",
        "^ab23cd",
        "%tests",
        "#build",
        "work:logs",
        "work",
    ] {
        let target = probe.parse().expect(probe);
        let token = taught_target_token(&target);
        assert!(
            skill.contains(token),
            "`{probe}` is a target, but the compiled agent skill never teaches \
             {token}; {SKILL_REMEDY}"
        );
    }
    assert!(
        skill.contains("`=`"),
        "the compiled agent skill must say that `=` is refused; {SKILL_REMEDY}"
    );
}

/// No help and no skill shows a target that is refused, as `work:1.0` is.
#[test]
fn no_help_shows_a_target_that_is_refused() {
    let mut help = root_long_help();
    all_long_help(Cli::spec().root, &mut help);
    for topic in ["targets", "json", "remote", "environment", "exit-codes"] {
        help.push_str(&crate::help_topic(topic).expect(topic));
    }
    help.push_str(&crate::skill::render(crate::skill::SkillScope::Full));
    let words = help.split(|c: char| c.is_whitespace() || "`'\"(),;".contains(c));
    let words = words.map(|word| word.trim_end_matches('.'));
    // More digits are those of a port.
    let is_meant = |word: &&str| {
        let is_key =
            |key: &str| key.len() > 4 && key.bytes().all(|byte| byte.is_ascii_alphanumeric());
        let in_session = |(name, after): (&str, &str)| !name.is_empty() && after.len() < 4;
        word.strip_prefix('^').is_some_and(is_key) || word.split_once(':').is_some_and(in_session)
    };
    let refused: Vec<_> = words
        .filter(is_meant)
        .filter(|word| {
            let read = word.parse::<Target>();
            let counts = word.contains(":N") || word.contains(":T.") || word.contains(":W");
            counts || matches!(read, Err(WordsError::Counted(_) | WordsError::Key(_)))
        })
        .collect();
    assert!(refused.is_empty(), "{refused:?}");
}
