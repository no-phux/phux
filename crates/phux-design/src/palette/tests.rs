use super::*;

/// A row that only has a title.
fn titled(title: &str) -> Fields<'_> {
    Fields {
        title,
        ..Fields::default()
    }
}

/// A row with a title and other fields, unboosted.
fn row<'a>(title: &'a str, aliases: &'a [&'a str], detail: Option<&'a str>) -> (Fields<'a>, i32) {
    let fields = Fields {
        title,
        aliases,
        detail,
    };
    (fields, 0)
}

/// The indices of `rows` in the order `rank` puts them.
fn order<'a>(query: &str, rows: impl IntoIterator<Item = (Fields<'a>, i32)>) -> Vec<usize> {
    rank(&Query::parse(query), rows)
        .into_iter()
        .map(|(i, _)| i)
        .collect()
}

fn titles<'a>(query: &str, rows: &[&'a str]) -> Vec<&'a str> {
    order(query, rows.iter().map(|title| (titled(title), 0)))
        .into_iter()
        .map(|i| rows[i])
        .collect()
}

fn matches(query: &str, title: &str) -> bool {
    score(&Query::parse(query), &titled(title)).is_some()
}

fn lit(query: &str, title: &str) -> String {
    let hit = score(&Query::parse(query), &titled(title)).expect("matches");
    title
        .chars()
        .enumerate()
        .map(|(i, c)| {
            if hit.title_positions.contains(&i) {
                c.to_ascii_uppercase()
            } else {
                c.to_ascii_lowercase()
            }
        })
        .collect()
}

#[test]
fn highlights_land_on_words_not_the_first_letters_met() {
    assert_eq!(
        lit("tab", "toggle a sidebar, tabs"),
        "toggle a sidebar, TABs"
    );
    // Two equally good word-start placements: the earlier one wins.
    assert_eq!(
        lit("ns", "next session or new session"),
        "Next Session or new session"
    );
}

#[test]
fn initials_find_the_title_whose_words_they_start() {
    assert_eq!(lit("ns", "new session"), "New Session");
    assert_eq!(
        titles("ns", &["Rename session", "Next session", "New session"]),
        ["New session", "Next session"],
        "both start their words; the shorter wins the tie, and the 'n' \
         inside 'Rename' is no initial"
    );
}

#[test]
fn every_word_must_match_in_any_order() {
    let rows = [
        "Tabs on the left",
        "Tabs on the right",
        "Focus pane on the left",
        "New tab",
    ];
    assert_eq!(titles("left tab", &rows), ["Tabs on the left"]);
    assert_eq!(titles("tab left", &rows), ["Tabs on the left"]);
    assert!(titles("tab nowhere", &rows).is_empty());
}

#[test]
fn exact_then_prefix_then_word_starts_then_fragments() {
    let rows = [
        "Detach other clients",
        "Split right",
        "Detach",
        "Close tab (detaches)",
    ];
    assert_eq!(
        titles("detach", &rows),
        ["Detach", "Detach other clients", "Close tab (detaches)"]
    );
}

#[test]
fn shorter_titles_win_ties() {
    assert_eq!(
        titles("zoom", &["Zoom pane to fill the tab", "Zoom pane"]),
        ["Zoom pane", "Zoom pane to fill the tab"]
    );
}

#[test]
fn aliases_answer_without_lighting_the_title() {
    let (detach, _) = row("Detach", &["exit", "quit", "leave"], None);
    let hit = score(&Query::parse("quit"), &detach).expect("an alias answers");
    assert!(hit.title_positions.is_empty());
    assert_eq!(
        order(
            "quit",
            [row("Detach", &["quit"], None), row("Quiet mode", &[], None)]
        ),
        [0],
        "a whole alias answers; 'quit' is only scattered through 'quiet'"
    );
}

#[test]
fn a_title_match_outranks_an_alias_match() {
    let rows = [
        row("Kill pane", &["close"], None),
        row("Close tab", &[], None),
    ];
    assert_eq!(order("close", rows), [1, 0]);
}

#[test]
fn detail_matches_rank_below_title_matches() {
    let rows = [
        row("api", &[], Some("~/work/deploy")),
        row("deploy", &[], None),
    ];
    assert_eq!(order("deploy", rows), [1, 0]);
}

#[test]
fn smart_case_upper_case_is_exact() {
    assert!(!matches("Tab", "new tab"));
    assert!(matches("tab", "New Tab"));
}

#[test]
fn a_boost_reorders_close_matches_but_not_a_far_better_one() {
    let boosted = |first, second, boost| [(titled(first), 0), (titled(second), boost)];
    assert_eq!(
        order("split", boosted("Split right", "Split below", 0)),
        [0, 1]
    );
    assert_eq!(
        order("split", boosted("Split right", "Split below", 40)),
        [1, 0],
        "a recent row leads among equals"
    );
    assert_eq!(
        order("split", boosted("Split", "Split below", 40)),
        [0, 1],
        "recency never beats the exact title"
    );
}

#[test]
fn an_empty_query_keeps_catalog_order() {
    assert_eq!(titles("", &["b", "a", "c"]), ["b", "a", "c"]);
    assert_eq!(titles("   ", &["b", "a"]), ["b", "a"]);
}

#[test]
fn groups_follow_their_best_row() {
    let section = |row: usize| ["Commands", "Sessions", "Commands", "Panes"][row];
    let grouped = group(&[1, 0, 3, 2], section);
    assert_eq!(
        grouped,
        vec![
            ("Sessions", vec![1]),
            ("Commands", vec![0, 2]),
            ("Panes", vec![3])
        ]
    );
}

#[test]
fn unicode_and_long_titles_do_not_panic() {
    assert!(matches("éé", &"é".repeat(400)));
    assert!(matches("日本", "日本語 tab"));
    assert!(score(&Query::parse("x"), &Fields::default()).is_none());
}

#[test]
fn scattered_letters_only_answer_when_nothing_better_does() {
    let rows = [
        "Close Other Tabs",
        "Select All",
        "Settings",
        "Copy Settings",
    ];
    assert_eq!(
        titles("set", &rows),
        ["Settings", "Copy Settings"],
        "'set' starts a word in two titles; the rest only hold its letters"
    );
    assert_eq!(
        titles("stngs", &rows),
        ["Settings", "Copy Settings"],
        "a squeezed spelling still finds what it can when nothing is tight"
    );
    assert!(matches("ct", "Close Other Tabs"), "initials are tight");
    assert_eq!(lit("spr", "split right"), "SPlit Right");
    let scattered = score(&Query::parse("set"), &titled("Close Other Tabs"));
    assert!(scattered.is_some_and(|hit| hit.loose));
}
