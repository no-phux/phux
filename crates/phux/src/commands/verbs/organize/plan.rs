//! Which tab goes to which session: that of the repository most of it is in.
//!
//! A tab stays whole. A block that is in no repository, or that another
//! computer runs, counts for where it is, and so does one that is at home.

use std::collections::{BTreeMap, HashMap, HashSet};

use phux_core::project_identity::SessionProject;
use phux_core::{SessionKey, block::TabKey};
use serde::Serialize;

/// A session, with its tabs in order.
#[derive(Debug, Clone)]
pub(super) struct Place {
    pub(super) key: SessionKey,
    pub(super) name: String,
    pub(super) is_intake: bool,
    /// The repository it was made for.
    pub(super) repository: Option<SessionProject>,
    pub(super) tabs: Vec<Tab>,
}

#[derive(Debug, Clone)]
pub(super) struct Tab {
    pub(super) key: TabKey,
    /// Something in it is bound to something in another tab, and the server
    /// never parts the two.
    pub(super) is_held: bool,
    pub(super) blocks: Vec<Seen>,
}

/// A block of a tab.
#[derive(Debug, Clone)]
pub(super) struct Seen {
    pub(super) label: String,
    /// The repository its folder is in, or why there is none.
    pub(super) of: Result<SessionProject, String>,
}

#[derive(Debug, Default)]
pub(super) struct Plan {
    /// A session for each of these, by its name.
    pub(super) creates: Vec<(String, SessionProject)>,
    pub(super) moves: Vec<Move>,
    pub(super) renames: Vec<Rename>,
    pub(super) stays: Vec<Stay>,
}

#[derive(Debug, Serialize)]
pub(super) struct Move {
    #[serde(skip)]
    pub(super) tab: TabKey,
    pub(super) blocks: Vec<String>,
    pub(super) from: String,
    pub(super) to: String,
    /// How many of the blocks are in the repository.
    pub(super) belong: usize,
    #[serde(skip)]
    pub(super) checkout: String,
    /// The session, when there is one already.
    #[serde(skip)]
    pub(super) there: Option<SessionKey>,
}

#[derive(Debug, Serialize)]
pub(super) struct Rename {
    #[serde(skip)]
    pub(super) session: SessionKey,
    pub(super) from: String,
    pub(super) to: String,
}

#[derive(Debug, Serialize)]
pub(super) struct Stay {
    pub(super) blocks: Vec<String>,
    pub(super) session: String,
    pub(super) why: String,
}

impl Place {
    fn keeps(&self, blocks: Vec<String>, why: &str) -> Stay {
        Stay {
            blocks,
            session: self.name.clone(),
            why: why.to_owned(),
        }
    }

    fn blocks(&self) -> impl Iterator<Item = &Seen> {
        self.tabs.iter().flat_map(|tab| &tab.blocks)
    }

    fn repositories(&self) -> impl Iterator<Item = &SessionProject> {
        self.blocks().filter_map(|block| block.of.as_ref().ok())
    }
}

impl Plan {
    pub(super) const fn is_empty(&self) -> bool {
        self.moves.is_empty() && self.renames.is_empty()
    }

    /// Where all goes that is in the session `only`, or in any.
    pub(super) fn of(places: &[Place], only: Option<&str>) -> Self {
        let mut plan = Self::default();
        let mut homes = Homes::of(places);
        let is_meant = |place: &&Place| only.is_none_or(|only| place.name == only);
        for place in places.iter().filter(is_meant) {
            plan.renames.extend(homes.adopt(place));
        }
        for place in places.iter().filter(is_meant) {
            for tab in &place.tabs {
                plan.settle(&mut homes, place, tab);
            }
        }
        plan
    }

    fn settle(&mut self, homes: &mut Homes, place: &Place, tab: &Tab) {
        let blocks = &tab.blocks;
        let labels = || blocks.iter().map(|block| block.label.clone()).collect();
        let abroad = || {
            let all = blocks.iter().filter_map(|block| block.of.as_ref().ok());
            all.filter(|of| !homes.has(place, of))
        };
        if abroad().next().is_none() {
            self.stays.extend(blocks.iter().filter_map(|block| {
                let why = block.of.as_ref().err()?;
                Some(place.keeps(vec![block.label.clone()], why))
            }));
            return;
        }
        let Some((goes_to, belong)) = most(abroad(), blocks.len()) else {
            let why = "a tab stays whole, and no repository has most of it";
            self.stays.push(place.keeps(labels(), why));
            return;
        };
        if tab.is_held {
            let why = "something in its tab is bound to something in another";
            self.stays.push(place.keeps(labels(), why));
            return;
        }
        let goes_to = goes_to.clone();
        let (blocks, checkout) = (labels(), goes_to.checkout.clone());
        let (there, to) = homes.home(goes_to, &mut self.creates);
        self.moves.push(Move {
            tab: tab.key,
            blocks,
            from: place.name.clone(),
            to,
            belong,
            checkout,
            there,
        });
    }
}

/// The repository that has more of `total` blocks than any other place, where
/// `abroad` are those that are not at home. The rest of them stays.
fn most<'a>(
    abroad: impl Iterator<Item = &'a SessionProject>,
    total: usize,
) -> Option<(&'a SessionProject, usize)> {
    let mut votes: BTreeMap<&str, (&SessionProject, usize)> = BTreeMap::new();
    for of in abroad {
        votes.entry(&of.id).or_insert((of, 0)).1 += 1;
    }
    let at_home = total - votes.values().map(|(_, count)| count).sum::<usize>();
    let first = votes.values().max_by_key(|(_, count)| *count)?;
    let as_many = votes.values().filter(|(_, count)| *count == first.1);
    (first.1 > at_home && as_many.count() == 1).then_some(*first)
}

/// The session of each repository, and the names that are taken.
struct Homes {
    by_repository: HashMap<String, (Option<SessionKey>, String)>,
    taken: HashSet<String>,
}

impl Homes {
    fn of(places: &[Place]) -> Self {
        let mut homes = Self {
            by_repository: HashMap::new(),
            taken: places.iter().map(|place| place.name.clone()).collect(),
        };
        let places = || places.iter().filter(|place| !place.is_intake);
        for place in places() {
            if let Some(of) = &place.repository {
                homes.settle(place, of);
            }
        }
        // One that has the name of a repository, and something of it.
        for place in places().filter(|place| place.repository.is_none()) {
            if let Some(of) = place.repositories().find(|of| of.name == place.name) {
                homes.settle(place, of);
            }
        }
        homes
    }

    fn settle(&mut self, place: &Place, of: &SessionProject) {
        let home = (Some(place.key), place.name.clone());
        self.by_repository.entry(of.id.clone()).or_insert(home);
    }

    /// Whether what is of this repository is where it belongs.
    fn has(&self, place: &Place, of: &SessionProject) -> bool {
        let is_its_own = place.repository.as_ref().is_some_and(|its| its.id == of.id);
        let home = self.by_repository.get(&of.id);
        is_its_own || home.is_some_and(|(key, _)| *key == Some(place.key))
    }

    /// A session with no more than a number for a name, and all of it in one
    /// repository that has no session, becomes that one's.
    fn adopt(&mut self, place: &Place) -> Option<Rename> {
        let is_number = place.name.bytes().all(|byte| byte.is_ascii_digit());
        if place.is_intake || !is_number || place.repository.is_some() {
            return None;
        }
        let first = place.repositories().next()?;
        let is_whole = place
            .blocks()
            .all(|block| block.of.as_ref().is_ok_and(|of| of.id == first.id));
        let is_new = !self.by_repository.contains_key(&first.id);
        if !is_whole || !is_new || !self.taken.insert(first.name.clone()) {
            return None;
        }
        let home = (Some(place.key), first.name.clone());
        self.by_repository.insert(first.id.clone(), home);
        Some(Rename {
            session: place.key,
            from: place.name.clone(),
            to: first.name.clone(),
        })
    }

    /// The session of a repository, which is one to make if there is none.
    fn home(
        &mut self,
        of: SessionProject,
        creates: &mut Vec<(String, SessionProject)>,
    ) -> (Option<SessionKey>, String) {
        if let Some(home) = self.by_repository.get(&of.id) {
            return home.clone();
        }
        let mut name = of.name.clone();
        let mut number = 2_u32;
        while !self.taken.insert(name.clone()) {
            name = format!("{}-{number}", of.name);
            number += 1;
        }
        let home = (None, name.clone());
        self.by_repository.insert(of.id.clone(), home.clone());
        creates.push((name, of));
        home
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repository(name: &str) -> SessionProject {
        SessionProject {
            id: format!("example.org/{name}"),
            name: name.to_owned(),
            checkout: format!("/src/{name}"),
            branch: None,
            linked_worktree: false,
            host: None,
        }
    }

    /// A tab for each word, with a block for each letter: `-` is in none.
    fn place(key: u8, name: &str, tabs: &[&str]) -> Place {
        let block = |letter: char| Seen {
            label: letter.to_string(),
            of: match letter {
                '-' => Err("nowhere".to_owned()),
                letter => Ok(repository(&letter.to_string())),
            },
        };
        let tab = |(tab, at): (&&str, u8)| Tab {
            key: TabKey::from_bytes([at; 16]),
            is_held: false,
            blocks: tab.chars().map(block).collect(),
        };
        Place {
            key: SessionKey::from_bytes([key; 16]),
            name: name.to_owned(),
            is_intake: false,
            repository: None,
            tabs: tabs.iter().zip(1..).map(tab).collect(),
        }
    }

    fn moves(plan: &Plan) -> Vec<(String, &str)> {
        let moves = plan.moves.iter();
        moves
            .map(|one| (one.blocks.concat(), one.to.as_str()))
            .collect()
    }

    #[test]
    fn a_tab_goes_whole_where_most_of_it_belongs() {
        let work = place(1, "work", &["aa", "aab", "a-", "ab", "aabc", "a--", "ab-"]);
        let plan = Plan::of(&[work], None);
        let whole = [("aa", "a"), ("aab", "a"), ("aabc", "a")];
        assert_eq!(moves(&plan), whole.map(|(tab, to)| (tab.to_owned(), to)));
        let stays: Vec<_> = plan.stays.iter().map(|stay| stay.blocks.concat()).collect();
        assert_eq!(stays, ["a-", "ab", "a--", "ab-"]);
    }

    #[test]
    fn what_is_bound_to_another_tab_stays() {
        let mut work = place(1, "work", &["a", "a"]);
        work.tabs[0].is_held = true;
        let plan = Plan::of(&[work], None);
        assert_eq!((plan.moves.len(), plan.stays.len()), (1, 1), "{plan:?}");
    }

    #[test]
    fn what_is_at_home_counts_for_it() {
        let sessions = [place(1, "a", &["ab", "abb", "a"]), place(2, "work", &["a"])];
        let plan = Plan::of(&sessions, None);
        let wanted = [("abb".to_owned(), "b"), ("a".to_owned(), "a")];
        assert_eq!(moves(&plan), wanted);
        assert_eq!(plan.creates.len(), 1);
        assert_eq!(plan.moves[1].there, Some(sessions[0].key));
        assert_eq!(moves(&Plan::of(&sessions, Some("work"))), wanted[1..]);
    }

    #[test]
    fn a_name_that_is_taken_gets_a_number() {
        let sessions = [place(1, "work", &["a"]), place(2, "a", &["-"])];
        assert_eq!(moves(&Plan::of(&sessions, None)), [("a".to_owned(), "a-2")]);
    }

    #[test]
    fn a_number_for_a_name_gives_way_to_the_repository() {
        let plan = Plan::of(&[place(1, "0", &["a", "aa"]), place(2, "1", &["a-"])], None);
        assert!(plan.moves.is_empty() && plan.creates.is_empty(), "{plan:?}");
        let [rename] = &plan.renames[..] else {
            panic!("{plan:?}");
        };
        assert_eq!((rename.from.as_str(), rename.to.as_str()), ("0", "a"));
    }
}
