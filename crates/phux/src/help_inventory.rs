//! Test-only guards on the generated CLI help.
//!
//! The rendered help itself is pinned byte-for-byte by the generated
//! reference docs; these tests lint what a diff would not catch: the root
//! page's grouping and width, internal ids leaking into `--help` (an
//! installed binary's user has no checkout), and the compiled agent skill
//! drifting from the selector grammar.

use phux_protocol::v2::words::{Target, WordsError};

use crate::Cli;

pub(crate) mod completers;
mod durations;
mod json_inventory;
mod pages;

/// Concatenate the long help of every command in the tree (root + all
/// subcommands), plain text, so id leaks anywhere in the surface are visible
/// to a single scan.
fn all_long_help(meta: &usage::spec::CommandMeta<'_>, buf: &mut String) {
    if let Some(page) = Cli::render_help(meta.cmd, true) {
        buf.push_str(&page);
        buf.push('\n');
    }
    for sub in meta.subcommands {
        if sub.cmd.name == "help" {
            continue;
        }
        all_long_help(sub, buf);
    }
}

/// Find `phux-<slug>` tokens whose slug looks like an internal ticket id.
/// Legitimate product tokens that share the `phux-` prefix (the `phux-ask`
/// title sentinel, a `phux-plugin.toml` manifest filename, crate names) are
/// allowlisted by their leading word; anything else — `phux-y8v6`,
/// `phux-foz.5`, `phux-l5xa` — is flagged.
fn ticket_like_tokens(help: &str) -> Vec<String> {
    const ALLOW: &[&str] = &[
        "plugin", "server", "web", "ask", "config", "core", "client", "protocol", "mcp",
    ];
    help.split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '-' | '.'))
        .filter_map(|token| {
            let slug = token.strip_prefix("phux-")?;
            (!slug.is_empty() && !ALLOW.iter().any(|word| slug.starts_with(word)))
                .then(|| token.to_owned())
        })
        .collect()
}

fn root_long_help() -> String {
    crate::render_help_page(Cli::command(), true, usage::help::Style::PLAIN).unwrap_or_default()
}

/// The groups the `phux help all` inventory is laid out in, in page order. Every
/// visible verb declares exactly one of them; the renderer prints the
/// groups in this order because the verbs' `extra.display_order` values are
/// numbered by group.
const GROUPS: &[&str] = &[
    "Sessions",
    "Tabs and panes",
    "Agents",
    "Machines",
    "Recording",
    "Maintain",
    "Scripting",
];

/// The most commands the `phux --help` start page may list; `phux help all`
/// lists the rest.
const ROOT_PAGE_MAX: usize = 12;

/// What only a server of phux 1.x does. Each says so and is not listed.
const REFUSED: [&str; 13] = [
    "api",
    "chat",
    "credentials",
    "fleet",
    "mission",
    "notify-mode",
    "organize",
    "pane",
    "perf",
    "process",
    "project",
    "share",
    "terminal",
];

#[test]
fn only_internal_commands_are_hidden_from_the_inventory() {
    let mut hidden: Vec<_> = Cli::spec()
        .root
        .subcommands
        .iter()
        .filter(|sub| sub.hide && sub.cmd.name != "help")
        .map(|sub| sub.cmd.name)
        .filter(|name| !REFUSED.contains(name))
        .collect();
    hidden.sort_unstable();
    assert_eq!(
        hidden,
        [
            "agent-pipe",
            "agent-stats-worker",
            "bootstrap",
            "creator",
            "gen-reference-docs",
            "host-pipe",
            "keeper",
            "preview-upgrade",
            "stdio-bridge",
            "target-pipe",
        ],
        "a root command disappeared from the public inventory"
    );
}

#[test]
fn every_visible_verb_declares_one_of_the_root_groups() {
    for sub in Cli::spec().root.subcommands {
        if sub.hide {
            continue;
        }
        let heading = sub
            .extra
            .help_heading
            .unwrap_or_else(|| panic!("`phux {}` declares no help_heading", sub.cmd.name));
        assert!(
            GROUPS.contains(&heading),
            "`phux {}` is filed under unknown group {heading:?}",
            sub.cmd.name
        );
        assert!(
            sub.extra.display_order.is_some(),
            "`phux {}` declares no display_order; the groups would interleave",
            sub.cmd.name
        );
    }
}

/// The verbs a grouped root page lists, in page order, and the group
/// headings it prints.
fn listed_verbs(page: &str) -> (Vec<String>, Vec<String>) {
    let mut listed = Vec::new();
    let mut headings_seen = Vec::new();
    let mut in_group = false;
    for line in page.lines() {
        if let Some(title) = line.strip_suffix(':')
            && GROUPS.contains(&title)
        {
            headings_seen.push(title.to_owned());
            in_group = true;
            continue;
        }
        if in_group && line.trim().is_empty() {
            in_group = false;
            continue;
        }
        if in_group
            && line.starts_with("  ")
            && !line.starts_with("   ")
            && let Some(name) = line.split_whitespace().next()
        {
            listed.push(name.to_owned());
        }
    }
    (listed, headings_seen)
}

/// The visible root verbs, sorted.
fn visible_verbs() -> Vec<String> {
    let mut verbs: Vec<_> = Cli::spec()
        .root
        .subcommands
        .iter()
        .filter(|sub| sub.cmd.name != "help" && !sub.hide)
        .map(|sub| sub.cmd.name.to_owned())
        .collect();
    verbs.sort();
    verbs
}

#[test]
fn help_all_has_one_complete_grouped_inventory() {
    let all = crate::help_topic("all").expect("`phux help all`");
    let (mut listed, headings_seen) = listed_verbs(&all);
    assert_eq!(
        headings_seen, GROUPS,
        "`phux help all` groups are missing, duplicated, or out of order"
    );
    listed.sort();
    assert_eq!(
        listed,
        visible_verbs(),
        "`phux help all` is incomplete or duplicated"
    );
    assert!(
        !all.contains("\nCommands:\n"),
        "an ungrouped `Commands:` section crept back into the inventory"
    );
}

/// `phux --help` and `phux help` lead with the `phux -h` start page and
/// end by pointing at the full inventory.
#[test]
fn root_page_is_the_start_page_and_points_at_the_rest() {
    let long = root_long_help();
    let short = crate::help::SHORT_HELP;
    let start_here = short.rsplit_once("\n\n").map_or(short, |(start, _)| start);
    assert!(
        long.starts_with(start_here),
        "--help drifted from -h:\n{long}"
    );
    let listed = start_here
        .split_once("Start here:\n")
        .map_or("", |(_, list)| list);
    let listed = listed.lines().filter(|line| line.starts_with("  ")).count();
    assert!(
        (1..=ROOT_PAGE_MAX).contains(&listed),
        "the start page lists {listed} commands (max {ROOT_PAGE_MAX})"
    );
    for verb in start_here.lines().filter_map(|line| {
        let (command, _) = line.strip_prefix("  phux ")?.split_once("  ")?;
        command
            .split_whitespace()
            .next()
            .filter(|word| !word.starts_with('-'))
    }) {
        assert!(
            crate::help::is_top_level_verb(verb),
            "the start page names `phux {verb}`, which is not a command"
        );
    }
    assert!(
        !long.contains("Sessions:"),
        "the grouped list belongs to `phux help all`"
    );
    for page in [long.as_str(), short] {
        assert!(page.contains("phux help all"), "lost the pointer:\n{page}");
    }
}

#[test]
fn maintenance_help_distinguishes_release_install_from_server_handoff() {
    let root_help = crate::help::render_inventory(usage::help::Style::PLAIN);
    for (verb, summary) in [
        ("update", "Download and install a phux release"),
        (
            "upgrade",
            "Switch the running server to the installed binary",
        ),
    ] {
        assert!(
            root_help.lines().any(|line| {
                line.trim_start()
                    .split_once(' ')
                    .is_some_and(|(name, about)| name == verb && about.trim_start() == summary)
            }),
            "`phux help all` is missing the summary for {verb}"
        );
        let command = Cli::command()
            .subcommands
            .iter()
            .find(|command| command.name == verb)
            .expect("maintenance command");
        let help = Cli::render_help(command, true).expect("maintenance help");
        assert_eq!(help.lines().next(), Some(summary));
    }
}

#[test]
fn root_long_help_fits_eighty_columns() {
    let long = root_long_help();
    for line in long.lines() {
        assert!(
            line.chars().count() <= 80,
            "root help line wider than 80 columns: {line:?}"
        );
    }
    assert!(
        !long.contains("ENVIRONMENT") && !long.contains("EXIT STATUS"),
        "the reference epilogue belongs to `phux help environment` / `phux help exit-codes`"
    );
    let footer = long
        .find("Learn more:")
        .expect("root help ends with the Learn more footer");
    let tail = &long[footer..];
    for pointer in [
        "phux help all",
        "phux help targets",
        "phux help json",
        "phux help remote",
        "phux help environment",
        "phux help exit-codes",
    ] {
        assert!(tail.contains(pointer), "Learn more footer lost {pointer}");
    }
}

/// What is wrong with one command's summary: the first paragraph of its
/// doc comment, shown in its parent's command list and atop its own page.
fn summary_problems(path: &str, about: &str, max_chars: usize) -> Vec<String> {
    let summary = about.split("\n\n").next().unwrap_or(about).trim();
    let mut problems = Vec::new();
    let chars = summary.chars().count();
    if chars > max_chars {
        problems.push(format!(
            "`{path}` summary is {chars} chars (max {max_chars}): {summary:?}"
        ));
    }
    if summary.ends_with('.') {
        problems.push(format!("`{path}` summary ends with a period: {summary:?}"));
    }
    if summary.contains(". ") || summary.contains(".\n") {
        problems.push(format!(
            "`{path}` summary is more than one sentence: {summary:?}"
        ));
    }
    if summary.starts_with(char::is_lowercase) {
        problems.push(format!("`{path}` summary starts lowercase: {summary:?}"));
    }
    problems
}

/// Walk every visible command below `meta`, collecting summary problems.
fn collect_summary_problems(
    meta: &usage::spec::CommandMeta<'_>,
    path: &str,
    out: &mut Vec<String>,
) {
    for sub in meta.subcommands {
        if sub.hide || sub.cmd.name == "help" {
            continue;
        }
        let sub_path = format!("{path} {}", sub.cmd.name);
        // A root verb's row fits one 80-column line beside the widest verb
        // name; a nested row may wrap once, never into a paragraph.
        let max_chars = if path == "phux" { 58 } else { 100 };
        out.extend(summary_problems(
            &sub_path,
            sub.about.unwrap_or_default(),
            max_chars,
        ));
        collect_summary_problems(sub, &sub_path, out);
    }
}

/// Every command's summary, at every level, is one short sentence with no
/// trailing period, so each command list reads as one table. The summary
/// is the first paragraph of the doc comment; the rest is the long page.
#[test]
fn command_summaries_are_short_and_unpunctuated() {
    let mut problems = Vec::new();
    collect_summary_problems(Cli::spec().root, "phux", &mut problems);
    assert!(
        problems.is_empty(),
        "{} summary problem(s):\n{}",
        problems.len(),
        problems.join("\n")
    );
}

#[test]
fn help_leaks_no_internal_ids() {
    let mut buf = String::new();
    all_long_help(Cli::spec().root, &mut buf);
    // The stderr banner is user-facing too; scan it with the help strings.
    buf.push_str(&crate::banner());
    buf.push('\n');

    assert!(
        !buf.contains("ADR-"),
        "user-facing help leaks an ADR reference; keep ADR ids in code \
         comments and docs, not help strings"
    );
    assert!(
        !buf.contains("docs/"),
        "user-facing help cites a repo-internal docs/ path; an installed \
         binary's user has no checkout — point at `phux help <verb>` or the \
         website instead"
    );
    for jargon in ["SPAWN_RESOURCE", "phux.agent/v1", " L3 "] {
        assert!(
            !buf.contains(jargon),
            "user-facing help leaks protocol jargon {jargon}"
        );
    }
    let leaks = ticket_like_tokens(&buf);
    assert!(
        leaks.is_empty(),
        "user-facing help leaks internal ticket id(s): {leaks:?}"
    );
}

#[test]
fn agent_args_all_carry_doc_comments() {
    let root = Cli::spec().root;
    let agent = root
        .subcommands
        .iter()
        .copied()
        .find(|sub| sub.cmd.name == "agent")
        .expect("no `agent` subcommand in the tree");
    for sub in agent.subcommands {
        if sub.cmd.name == "help" {
            continue;
        }
        assert!(
            sub.about.is_some(),
            "`phux agent {}` has no about/doc comment",
            sub.cmd.name
        );
        for flag in sub.flags {
            if flag
                .flag
                .longs
                .iter()
                .any(|name| matches!(*name, "help" | "version"))
            {
                continue;
            }
            assert!(
                flag.help.is_some(),
                "`phux agent {}` flag `{}` carries no doc comment visible \
                 in --help",
                sub.cmd.name,
                flag.flag.longs.first().copied().unwrap_or("?")
            );
        }
    }
}

/// The exit-status table left the root page for a topic; the topic must
/// render the canonical table, and the root page must point at it.
#[test]
fn help_topics_render_their_sources() {
    let exit = crate::help_topic("exit-codes").expect("exit-codes topic");
    assert_eq!(exit.trim_end(), crate::exit_codes::exit_status_section());
    for code in ["124", "125"] {
        assert!(
            exit.lines().any(|line| line.trim_start().starts_with(code)),
            "`phux help exit-codes` no longer documents {code}"
        );
    }
    for alias in ["exit-status", "exit"] {
        assert_eq!(crate::help_topic(alias), Some(exit.clone()));
    }

    let env = crate::help_topic("environment").expect("environment topic");
    assert_eq!(env, crate::environment::environment_section());
    assert!(env.contains("PHUX_PROFILE"), "missing profile selector");
    assert_eq!(crate::help_topic("env"), Some(env));

    let targets = crate::help_topic("targets").expect("targets topic");
    for sigil in [
        "name:TAB",
        "^key",
        "@N",
        "#tag",
        "%name",
        "host/@N",
        "`=` is refused",
    ] {
        assert!(targets.contains(sigil), "targets topic lost {sigil}");
    }
    assert_eq!(crate::help_topic("selectors"), Some(targets));

    assert_eq!(crate::help_topic("attach"), None, "a verb is not a topic");
    assert_eq!(crate::help_topic(""), None);

    assert!(root_long_help().contains("phux help exit-codes"));
}

/// The remedy every skill-drift failure names.
const SKILL_REMEDY: &str = "document it in .agents/skills/using-phux/SKILL.md (the file \
     `phux skill` prints, compiled into the binary by include_str!)";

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

/// The load-bearing rules the skill exists to carry, pinned by name.
///
/// Each of these is a sentence an orchestrating agent gets wrong without it,
/// and each was a named gap before the skill was compiled in:
/// the am-I-inside-phux check (phux injects both variables into every pane it
/// spawns, and the skill never said so, so an agent could not avoid prompting
/// itself); the level-versus-edge distinction (a level read of `idle` is
/// equally true of a crashed pane, so a completion gate MUST require an
/// observed transition); and the two timeout codes, which mean different
/// things and are routinely conflated.
#[test]
fn skill_teaches_the_load_bearing_rules() {
    let skill = crate::skill::render(crate::skill::SkillScope::Quick);
    for needle in [
        "PHUX_TERMINAL_ID",
        "PHUX_SOCKET",
        "observed transition",
        "level read",
        "124",
        "125",
        "Leave no clutter",
    ] {
        assert!(
            skill.contains(needle),
            "the compiled agent skill no longer teaches {needle:?}; it is one \
             of the rules the skill exists to carry"
        );
    }
}

/// The skill is read by agents driving an INSTALLED binary, so it may not
/// cite anything only a checkout has — the same rule `help_leaks_no_internal_ids`
/// applies to `--help`. Repo paths, ADR numbers, and bead ids all belong in
/// the source and the docs tree, not in the text a stranger's `phux skill`
/// prints.
#[test]
fn skill_cites_nothing_only_a_checkout_has() {
    let skill = crate::skill::render(crate::skill::SkillScope::Full);
    assert!(
        !skill.contains("ADR-"),
        "the compiled agent skill cites an ADR; its reader has no checkout"
    );
    assert!(
        !skill.contains("docs/"),
        "the compiled agent skill cites a repo-internal docs/ path; point at \
         `phux help <verb>` instead"
    );
    let leaks = ticket_like_tokens(&skill);
    assert!(
        leaks.is_empty(),
        "the compiled agent skill leaks internal ticket id(s): {leaks:?}"
    );
}
