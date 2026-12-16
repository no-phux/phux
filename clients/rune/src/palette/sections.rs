//! The palette's list in sections, the grammar the phone's Sessions page
//! reads in: what needs you first, then terminals, sessions, commands and
//! themes; while typing, the best match alone as the top hit, then the
//! rest grouped by kind in the order each group's best match ranks.
//!
//! Grouping only reorders whole runs of [`Hit`]s; the ranking inside a
//! group, and so what `rank` scored, is left as it was.

use super::{Addressable, Hit, Item, Target};

mod families;
mod recent;
pub(crate) use recent::{Visited, recent_first};

pub(crate) const NEEDS_YOU: &str = "Needs you";
pub(crate) const TOP_HIT: &str = "Top hit";
pub(crate) const SUGGESTED: &str = "Suggested";
pub(crate) const TERMINALS: &str = "Panes";
pub(crate) const WINDOWS: &str = "Windows";
pub(crate) const SESSIONS: &str = "Sessions";
pub(crate) const CREATE: &str = "Create";
pub(crate) const COMMANDS: &str = "Commands";
pub(crate) const THEMES: &str = "Themes";
pub(crate) const SETTINGS: &str = "Settings";
pub(crate) const FILES: &str = "Files";

/// An item kind the palette puts first, ahead of its own section.
pub(crate) const SUGGESTED_KIND: &str = "suggested";

/// Return on a provider name should reopen work before creating more.
/// Leave explicit creation, title matches and tab groups in ranked order.
pub(crate) fn prefer_resume(hits: &mut [Hit], shown: &[Addressable], query: &str) {
    if hits.first().is_none_or(|hit| hit.item.kind != "create") {
        return;
    }
    let Some(index) = hits.iter().position(|hit| hit.item.kind == "conversation") else {
        return;
    };
    let Target::Terminal { id, .. } = &hits[index].item.target else {
        return;
    };
    let provider = shown
        .iter()
        .find(|r| r.id == *id)
        .and_then(|r| r.agent.as_ref())
        .and_then(|agent| agent.provider.as_deref());
    if provider.is_some_and(|name| name.eq_ignore_ascii_case(query)) {
        hits[..=index].rotate_right(1);
    }
}

/// The section an item belongs to, by what it is.
pub(crate) fn section(item: &Item) -> &'static str {
    match (&item.target, item.kind) {
        (_, SUGGESTED_KIND) => SUGGESTED,
        (_, "create")
        | (Target::NewSession(_) | Target::NewWorktree(_) | Target::RunInTab(_), _) => CREATE,
        (Target::Theme(_), _) => THEMES,
        (Target::Setting(_), _) => SETTINGS,
        (Target::Session(_), _) => SESSIONS,
        (Target::Path(_), _) => FILES,
        (_, "document") => WINDOWS,
        (_, "terminal" | "conversation" | "tab" | "pane") => TERMINALS,
        _ => COMMANDS,
    }
}

/// Whether the first of `hits` stands alone as the top hit: there is a
/// query, something else to group, and it is not a tab's heading, whose
/// terminals follow it.
fn leads(hits: &[Hit], typed: bool) -> bool {
    typed && hits.len() > 1 && hits[0].item.kind != "tab" && section(&hits[0].item) != CREATE
}

/// What a search that found nothing offers instead: the query as a new
/// session's name, and as a command line to run in a new tab. Return
/// takes the first.
fn no_match(query: &str) -> Vec<Hit> {
    let line = query.trim();
    let session = Item {
        title: format!("New session \u{201c}{line}\u{201d}"),
        detail: "create".to_owned(),
        kind: "action",
        target: Target::NewSession(line.to_owned()),
    };
    let run = Item {
        title: format!("Run \u{201c}{line}\u{201d} in a new tab"),
        detail: "shell".to_owned(),
        kind: "action",
        target: Target::RunInTab(line.to_owned()),
    };
    [session, run]
        .into_iter()
        .map(|item| Hit {
            item,
            score: 0,
            matched: Vec::new(),
        })
        .collect()
}

/// The section a hit is listed under: a pane asking for you leads an
/// empty list in its own.
fn label(hit: &Hit, typed: bool, urgent: &impl Fn(&Item) -> bool) -> &'static str {
    if !typed && matches!(hit.item.kind, "terminal" | "conversation") && urgent(&hit.item) {
        NEEDS_YOU
    } else {
        section(&hit.item)
    }
}

/// `hits` with each section's rows together: Needs you first, the rest
/// in the order their first row came. With a query the best match stays
/// first, alone, as the top hit. `urgent` says whether a pane needs
/// you.
pub(crate) fn arrange(mut hits: Vec<Hit>, query: &str, urgent: impl Fn(&Item) -> bool) -> Vec<Hit> {
    let typed = !query.trim().is_empty();
    if typed && hits.is_empty() {
        return no_match(query);
    }
    // Choose the visible candidate set by rank, before grouping it. Keep
    // overflow for the result count, never in place of a stronger match.
    // An empty query still brings every urgent item to the front.
    let overflow = if typed {
        hits.split_off(hits.len().min(super::ROWS))
    } else {
        Vec::new()
    };
    let lead = usize::from(leads(&hits, typed));
    // Assign sections their first-seen rank while visiting hits in score order.
    let mut order = std::collections::BTreeMap::from([(NEEDS_YOU, 0)]);
    let mut rest: Vec<_> = hits
        .split_off(lead)
        .into_iter()
        .enumerate()
        .map(|(index, hit)| {
            let section = label(&hit, typed, &urgent);
            (*order.entry(section).or_insert(index + 1), hit)
        })
        .collect();
    // Stable: each group keeps its rows in their ranked order.
    rest.sort_by_key(|(rank, _)| *rank);
    let rest = rest.into_iter().map(|(_, hit)| hit).collect();
    hits.extend(if typed { families::gather(rest) } else { rest });
    hits.extend(overflow);
    hits
}

/// Where each section's heading goes in arranged `hits`: the row index it
/// sits above and its title. A list of one section has none.
pub(crate) fn headings(
    hits: &[Hit],
    query: &str,
    urgent: impl Fn(&Item) -> bool,
) -> Vec<(usize, &'static str)> {
    let typed = !query.trim().is_empty();
    let top = leads(hits, typed);
    let mut out: Vec<(usize, &'static str)> = Vec::new();
    for (index, hit) in hits.iter().enumerate() {
        let at = if index == 0 && top {
            TOP_HIT
        } else {
            label(hit, typed, &urgent)
        };
        if out.last().is_none_or(|(_, last)| *last != at) {
            out.push((index, at));
        }
    }
    if out.len() < 2 {
        out.clear();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::Shortcut;
    use phux_protocol::ids::ResourceId;

    fn hit(title: &str, kind: &'static str, target: Target) -> Hit {
        Hit {
            item: Item {
                title: title.to_owned(),
                detail: String::new(),
                kind,
                target,
            },
            score: 0,
            matched: Vec::new(),
        }
    }

    fn terminal(title: &str, n: u32) -> Hit {
        let target = Target::Terminal {
            id: ResourceId::local(n),
            session: "phux".to_owned(),
        };
        hit(title, "terminal", target)
    }

    fn command(title: &str) -> Hit {
        hit(title, "action", Target::Action(Shortcut::NewTerminal))
    }

    fn titles(hits: &[Hit]) -> Vec<&str> {
        hits.iter().map(|h| h.item.title.as_str()).collect()
    }

    fn needs(title: &'static str) -> impl Fn(&Item) -> bool {
        move |item: &Item| item.title == title
    }

    #[test]
    fn an_empty_list_leads_with_what_needs_you_and_keeps_its_order() {
        let hits = vec![
            terminal("a", 1),
            terminal("b", 2),
            hit("phux", "session", Target::Session("phux".into())),
            command("New tab"),
            hit("Nord", "theme", Target::Theme(Some("nord"))),
        ];
        let arranged = arrange(hits, "", needs("b"));
        assert_eq!(titles(&arranged), ["b", "a", "phux", "New tab", "Nord"]);
        let heads = headings(&arranged, "", needs("b"));
        assert_eq!(
            heads,
            [
                (0, NEEDS_YOU),
                (1, TERMINALS),
                (2, SESSIONS),
                (3, COMMANDS),
                (4, THEMES)
            ]
        );
    }

    #[test]
    fn a_query_keeps_its_top_hit_then_groups_by_best_rank() {
        let hits = vec![
            command("Rename tab"),
            terminal("restyle", 1),
            command("Restore"),
            terminal("review", 2),
            hit("Retro", "theme", Target::Theme(Some("retro"))),
            command("Retry"),
        ];
        let arranged = arrange(hits, "re", needs("review"));
        assert_eq!(
            titles(&arranged),
            [
                "Rename tab",
                "restyle",
                "review",
                "Restore",
                "Retry",
                "Retro"
            ]
        );
        let heads = headings(&arranged, "re", needs("review"));
        assert_eq!(
            heads,
            [(0, TOP_HIT), (1, TERMINALS), (3, COMMANDS), (5, THEMES)]
        );
    }

    #[test]
    fn one_section_or_one_row_has_no_headings() {
        let only = vec![command("a"), command("b")];
        assert!(headings(&only, "", |_| false).is_empty());
        let one = vec![command("a")];
        assert!(headings(&arrange(one, "a", |_| false), "a", |_| false).is_empty());
    }

    #[test]
    fn a_tab_heading_keeps_its_terminals_and_is_no_top_hit() {
        let tab = |title: &str, kind| {
            let mut h = terminal(title, 1);
            h.item.kind = kind;
            h
        };
        let hits = vec![tab("work", "tab"), tab("one", "pane"), command("x")];
        let arranged = arrange(hits, "w", |_| false);
        assert_eq!(titles(&arranged), ["work", "one", "x"]);
        let heads = headings(&arranged, "w", |_| false);
        assert_eq!(heads, [(0, TERMINALS), (2, COMMANDS)]);
    }

    #[test]
    fn suggestions_and_creations_have_their_own_sections() {
        let suggested = hit("Paste", SUGGESTED_KIND, Target::Action(Shortcut::Paste));
        assert_eq!(section(&suggested.item), SUGGESTED);
        let new = hit("New", "action", Target::NewSession("x".into()));
        assert_eq!(section(&new.item), CREATE);
    }

    #[test]
    fn grouping_cannot_evict_a_stronger_match_past_the_visible_row_cap() {
        let mut hits = vec![terminal("top", 1), terminal("second", 2), command("strong")];
        hits.extend((3..=80).map(|id| terminal(&format!("weak {id}"), id)));
        for (index, hit) in hits.iter_mut().enumerate() {
            hit.score = 1000 - i32::try_from(index).unwrap();
        }
        let mut expected: Vec<_> = hits[..super::super::ROWS]
            .iter()
            .map(|h| h.item.title.clone())
            .collect();
        let total = hits.len();
        let arranged = arrange(hits, "query", |_| false);
        assert_eq!(arranged.len(), total, "the result count includes overflow");
        let mut visible: Vec<_> = arranged[..super::super::ROWS]
            .iter()
            .map(|h| h.item.title.clone())
            .collect();
        expected.sort();
        visible.sort();
        assert_eq!(
            visible, expected,
            "grouping only presents the best-ranked candidate set"
        );
    }
}
