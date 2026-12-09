//! A family of commands stays together in a search: `Resize pane` Left,
//! Right, Up and Down score a point or two apart by their lengths alone,
//! which would scatter them among unrelated commands. Each family is
//! listed where its best member ranks, its members in the command table's
//! order, so the four directions always read in one fixed order.

use super::super::{Hit, Target};

/// A hit's command family and its place in the table, when it has one.
fn family(hit: &Hit) -> Option<(&'static str, usize)> {
    let Target::Action(action) = hit.item.target else {
        return None;
    };
    let command = crate::keys::command(action)?;
    Some((command.family()?, command.place()))
}

/// `hits` with each command family gathered at its best member's place.
pub(super) fn gather(hits: Vec<Hit>) -> Vec<Hit> {
    let families: Vec<_> = hits.iter().map(family).collect();
    let mut placed: Vec<&'static str> = Vec::new();
    let mut taken = vec![false; hits.len()];
    let mut order = Vec::with_capacity(hits.len());
    for (index, kin) in families.iter().enumerate() {
        if taken[index] {
            continue;
        }
        let Some((name, _)) = *kin else {
            taken[index] = true;
            order.push(index);
            continue;
        };
        if placed.contains(&name) {
            continue;
        }
        placed.push(name);
        let mut members: Vec<usize> = (index..hits.len())
            .filter(|&at| families[at].is_some_and(|(n, _)| n == name))
            .collect();
        members.sort_by_key(|&at| families[at].map(|(_, place)| place));
        for &at in &members {
            taken[at] = true;
        }
        order.extend(members);
    }
    let mut slots: Vec<Option<Hit>> = hits.into_iter().map(Some).collect();
    order
        .into_iter()
        .filter_map(|at| slots[at].take())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::Shortcut;
    use crate::palette::Item;

    fn command(action: Shortcut) -> Hit {
        let command = crate::keys::command(action).expect("a command");
        Hit {
            item: Item {
                title: command.label(),
                detail: String::new(),
                kind: "action",
                target: Target::Action(action),
            },
            score: 0,
            matched: Vec::new(),
        }
    }

    #[test]
    fn a_family_is_listed_together_where_its_best_member_ranks() {
        use Shortcut as S;
        let hits = [
            S::RenameTab,
            S::ResizeUp,
            S::RestoreSessions,
            S::ResizeLeft,
            S::RenameSession,
            S::ResizeDown,
            S::ResizeRight,
        ]
        .map(command)
        .to_vec();
        let titles: Vec<_> = gather(hits).into_iter().map(|h| h.item.title).collect();
        assert_eq!(
            titles,
            [
                "Rename tab",
                "Resize pane left",
                "Resize pane right",
                "Resize pane up",
                "Resize pane down",
                "Restore sessions",
                "Rename session",
            ]
        );
    }

    #[test]
    fn families_are_ways_and_steps_and_a_lone_command_has_none() {
        let family = |action| crate::keys::command(action).and_then(crate::keys::Command::family);
        assert_eq!(family(Shortcut::FocusUp), Some("Focus Pane"));
        assert_eq!(family(Shortcut::PreviousTab), Some("Tab"));
        assert_eq!(family(Shortcut::Paste), None);
    }
}
