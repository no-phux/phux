//! A pane whose details haven't arrived is never called by its raw id
//! (`@9`): its header says where it is, or just "Pane", and the name
//! crossfades in over that when it comes.

use phux_protocol::ids::ResourceId;
use rune::Runtime;

use crate::desk::Desk;
use crate::test_support::drive::run_frames;
use crate::test_support::scene::Scene;
use crate::test_support::{GALLERY, SCALE};

/// The gallery's split, two terminals side by side, before the server has
/// described either: the panes are laid out, their resources unknown.
/// The second has said where it is.
fn undescribed() -> Runtime<Desk> {
    let scene = Scene::new(str::to_owned, true);
    let mut rt = crate::test_support::app(scene.desk, GALLERY, SCALE);
    rt.frame(0.0);
    rt.update(Scene::arrive(scene.topology, scene.agents));
    run_frames(&mut rt, 3);
    rt.update(|d, _| {
        let topology = d.connection.topology.as_mut().expect("a topology");
        topology.resources.clear();
        for pane in &mut topology.panes {
            pane.cwd = (pane.terminal_id == ResourceId::local(2))
                .then(|| "/Users/me/workspace/phux".to_owned());
        }
    });
    run_frames(&mut rt, 3);
    rt
}

/// `^@\d+$`: a resource id as `Display` writes it.
fn raw_id(words: &str) -> bool {
    words
        .strip_prefix('@')
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Every word the window draws or names, live or leaving.
fn said(rt: &Runtime<Desk>) -> Vec<String> {
    (rt.elements().into_iter())
        .flat_map(|e| [e.text, e.label])
        .flatten()
        .collect()
}

fn header_words(rt: &Runtime<Desk>, key: &str) -> Option<String> {
    (rt.elements().into_iter())
        .find(|e| !e.exiting && e.key.as_deref() == Some(key))
        .and_then(|e| e.text)
}

#[test]
fn no_view_text_is_a_raw_pane_id() {
    let rt = undescribed();
    let raw: Vec<_> = said(&rt).into_iter().filter(|w| raw_id(w)).collect();
    assert!(raw.is_empty(), "raw ids on screen: {raw:?}");
    let pending = header_words(&rt, "pane-title-pending");
    assert!(
        pending.is_some_and(|w| w == "phux" || w == "Pane"),
        "a stand-in names the pane"
    );
    let names: Vec<_> = (rt.elements().into_iter())
        .filter(|e| e.key.as_deref() == Some("pane-title-pending"))
        .filter_map(|e| e.text)
        .collect();
    assert!(names.contains(&"phux".to_owned()), "its folder: {names:?}");
    assert!(names.contains(&"Pane".to_owned()), "else Pane: {names:?}");
    assert!(!raw_id("@x") && raw_id("@9") && !raw_id("@"));
}

#[test]
fn the_name_crossfades_in_over_its_stand_in() {
    let mut rt = undescribed();
    rt.update(|d, _| {
        let topology = d.connection.topology.as_mut().expect("a topology");
        crate::test_support::server::terminal_resources(topology);
    });
    run_frames(&mut rt, 2);
    let elements = rt.elements();
    let leaving = (elements.iter())
        .find(|e| e.key.as_deref() == Some("pane-title-pending"))
        .expect("the stand-in, leaving");
    assert!(leaving.exiting, "it fades out rather than vanishing");
    let arriving = (elements.iter())
        .find(|e| !e.exiting && e.key.as_deref() == Some("pane-title"))
        .expect("the name");
    assert!(
        arriving.opacity < 1.0,
        "the name fades in rather than popping: {}",
        arriving.opacity
    );
    run_frames(&mut rt, 60);
    assert!(header_words(&rt, "pane-title-pending").is_none());
}
