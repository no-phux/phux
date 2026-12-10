//! Properties for fixed target-resolution bugs. Each property names the
//! fix it guards and fails on that fix's parent.
use super::*;
use crate::rename::{NamedSession, RenamePlan, plan_rename};
use phux_protocol::ids::{SessionId, WindowId};
use phux_protocol::wire::info::{ResourceInfo, SessionInfo, SessionSnapshot, WindowInfo};
use proptest::prelude::*;

/// Sessions `work` and `play`, panes @100-@102 in `work` and @200 in `play`.
fn fixture() -> SessionSnapshot {
    let (work, play) = (SessionId::new(1), SessionId::new(2));
    let (w0, w1, p0) = (WindowId::new(10), WindowId::new(11), WindowId::new(20));
    SessionSnapshot::new(work, w0, ResourceId::local(100))
        .with_sessions(vec![
            SessionInfo::new(work, "work"),
            SessionInfo::new(play, "play"),
        ])
        .with_windows(vec![
            WindowInfo::new(w0, work, "shell").with_index(0),
            WindowInfo::new(w1, work, "editor").with_index(1),
            WindowInfo::new(p0, play, "shell").with_index(0),
        ])
        .with_resources(vec![
            ResourceInfo::new(ResourceId::local(100), w0, 80, 24),
            ResourceInfo::new(ResourceId::local(101), w1, 80, 24),
            ResourceInfo::new(ResourceId::local(102), w1, 80, 24),
            ResourceInfo::new(ResourceId::local(200), p0, 80, 24),
        ])
}

/// The pane a verb that acts on one pane picks for `selector`, as the
/// shared resolver does: a `#tag` on several panes is refused, else the
/// focused or first candidate.
fn single_pane(
    selector: &Selector,
    candidates: &[ResourceId],
    snapshot: &SessionSnapshot,
) -> Result<ResourceId, String> {
    if let Some(message) = ambiguous_tag(selector, candidates, snapshot) {
        return Err(message);
    }
    pick_target_pane(candidates, &snapshot.focused_resource).ok_or_else(|| "miss".to_owned())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 512, ..ProptestConfig::default() })]

    /// A session name rename accepts is one the selector grammar reads back
    /// as that session, so every verb can reach it by name; a non-blank
    /// name that reads back is accepted.
    ///
    /// Fix de90ce93f: `phux rename work ""`, `x:y` and `@3` were accepted
    /// and no selector could address the session again.
    #[test]
    fn a_session_name_is_accepted_exactly_when_its_selector_reads_it_back(
        name in "[a-z@#%:/.=^ -]{0,5}",
    ) {
        let sessions = [NamedSession { id: SessionId::new(1), name: "work" }];
        let accepted = !matches!(plan_rename(&sessions, "work", &name), RenamePlan::Refused(_));
        let reads_back = matches!(parse(&name), Ok(Selector::Session(ref parsed)) if *parsed == name);
        prop_assert_eq!(accepted, reads_back && !name.trim().is_empty(), "{:?} parses as {:?}", name, parse(&name));
    }

    /// A `#tag` on two or more panes is never narrowed to one of them by a
    /// verb that acts on one pane: it is refused, naming every match. A tag
    /// on one pane resolves to it.
    ///
    /// Fix 84ca7494c (#3288): with two panes tagged `tests`, single-pane
    /// verbs acted on the focused or first match and exited 0.
    #[test]
    fn a_tag_on_several_panes_is_refused_by_a_single_pane_verb(
        tagged in proptest::sample::subsequence(vec![100u32, 101, 102, 200], 1..=4),
    ) {
        let snapshot = fixture();
        let tags: TagIndex = tagged
            .iter()
            .map(|id| (ResourceId::local(*id), vec!["tests".to_owned()]))
            .collect();
        let selector = parse("#tests").expect("tag");
        let candidates = resolve_with_tags(&selector, &snapshot, &tags);
        prop_assert_eq!(candidates.len(), tagged.len());
        match single_pane(&selector, &candidates, &snapshot) {
            Ok(id) => prop_assert_eq!((tagged.len(), id), (1, ResourceId::local(tagged[0]))),
            Err(message) => {
                prop_assert!(tagged.len() >= 2, "{}", message);
                for id in &tagged {
                    prop_assert!(message.contains(&format!("@{id}")), "{} omits @{}", message, id);
                }
            }
        }
    }
}
