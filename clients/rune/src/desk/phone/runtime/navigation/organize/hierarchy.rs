//! A crowded Sessions page keeps named tabs and their panes together.
use super::*;
use crate::desk::Tab;

const SIZES: [(u32, u32); 2] = [(320, 568), (393, 852)];
const SESSIONS: u32 = 12;

fn crowded(size: (u32, u32)) -> (std::sync::Arc<Client>, Runtime<Desk>) {
    let (client, mut rt) = fixture();
    rt.set_viewport((size.0 as f32, size.1 as f32), 1.0);
    let window = WindowId::new(1);
    let mut sessions = Vec::new();
    let mut resources = Vec::new();
    for id in 1..=SESSIONS {
        let session = SessionId::new(id);
        sessions.push(SessionInfo::new(session, format!("Workspace {id:02}")));
        let first = 3 * id - 2;
        for (pane, title) in (first..).zip(["Editor", "Tests", "Shell"]) {
            resources.push(
                ResourceInfo::new(ResourceId::local(pane), window, 80, 24)
                    .with_session(Some(session))
                    .with_title(Some(title.into())),
            );
        }
    }
    set_inventory(
        &mut rt,
        &SessionSnapshot::new(SessionId::new(1), window, ResourceId::local(1))
            .with_sessions(sessions)
            .with_resources(resources),
    );
    rt.update(|d, _| {
        for id in 1..=SESSIONS {
            let first = 3 * id - 2;
            let key = u8::try_from(first).unwrap();
            let tabs = vec![
                Tab {
                    id: [key; 16],
                    name: format!("Release {id:02}"),
                    resources: [first, first + 1].map(ResourceId::local).to_vec(),
                    active: true,
                    stacked: Vec::new(),
                    locked: false,
                },
                Tab {
                    id: [key + 2; 16],
                    name: "Operations".into(),
                    resources: vec![ResourceId::local(first + 2)],
                    active: false,
                    stacked: Vec::new(),
                    locked: false,
                },
            ];
            if id == 1 {
                d.connection.tabs.list.clone_from(&tabs);
            }
            d.connection.tabs.by_session.insert(id, tabs);
        }
        show_quiet(d);
    });
    open(&mut rt);
    let _ = client.take_outbound();
    (client, rt)
}

fn tab_key(first: u8) -> String {
    format!("phone-session-tab-{}", num::hex(&[first; 16]))
}

fn assert_split(rt: &Runtime<Desk>, id: u32, first: u8, name: &str) {
    let section = crate::ui::element(rt, &format!("phone-session-section-{id}"));
    let tab = crate::ui::element(rt, &tab_key(first));
    assert!(tab.path.starts_with(&format!("{}/", section.path)));
    let prefix = format!("{}/", tab.path);
    let elements = rt.elements();
    let heading = elements
        .iter()
        .find(|e| e.path.starts_with(&prefix) && e.role == "heading")
        .expect("split tab heading");
    assert!(heading.label.as_deref().unwrap().contains(name));
    assert_eq!(heading.key, Some(format!("{}-heading", tab_key(first))));
    let title = format!("{}/", heading.path);
    assert!(elements.iter().any(|e| {
        e.path.starts_with(&title) && e.text.as_deref().is_some_and(|text| text.contains(name))
    }));
    for pane in [first, first + 1] {
        let row = crate::ui::element(rt, &format!("phone-session-pane-@{pane}"));
        assert!(row.path.starts_with(&prefix), "pane {pane} outside {name}");
        assert!(row.rect[1] >= heading.rect[1] + heading.rect[3] - 0.5);
        assert!(row.rect[0] + row.rect[2] <= section.rect[0] + section.rect[2] + 0.5);
        assert!(row.rect[3] >= 44.0);
    }
}

#[test]
fn crowded_sessions_count_tabs_and_fold_their_panes() {
    for size in SIZES {
        let (client, mut rt) = crowded(size);
        for id in 1..=SESSIONS {
            let header = crate::ui::element(&rt, &format!("phone-session-{id}"));
            let label = header.label.as_deref().unwrap();
            assert!(
                label.contains("2 tabs") && label.contains("3 panes"),
                "{label}"
            );
        }
        assert_split(&rt, 1, 1, "Release 01");
        for (at, expanded) in [(0.1, false), (0.4, true)] {
            tap(&mut rt, "phone-session-1", at);
            assert_eq!(rt.find("phone-session-add-1").is_some(), expanded);
            assert!(rt.find("phone-session-more-1").is_some());
            assert_eq!(rt.find(&tab_key(1)).is_some(), expanded);
            for pane in 1..=3 {
                assert_eq!(
                    rt.find(&format!("phone-session-pane-@{pane}")).is_some(),
                    expanded
                );
            }
            assert_split(&rt, 2, 4, "Release 02");
        }
        assert_split(&rt, 1, 1, "Release 01");
        crate::test_support::assert_no_input(&client);
    }
}

#[test]
fn crowded_sessions_open_on_a_pane_deep_in_the_current_session() {
    let (_, mut rt) = crowded(SIZES[0]);
    rt.update(|d, _| d.close_phone_navigation());
    settle_ticks(&mut rt);
    let session = SessionId::new(1);
    let window = WindowId::new(1);
    let resources = (1..=12)
        .map(|n| {
            ResourceInfo::new(ResourceId::local(n), window, 80, 24)
                .with_session(Some(session))
                .with_title(Some(format!("Pane {n}")))
        })
        .collect();
    set_inventory(
        &mut rt,
        &SessionSnapshot::new(session, window, ResourceId::local(1))
            .with_sessions(vec![SessionInfo::new(session, "Workspace 01")])
            .with_resources(resources),
    );
    rt.update(|d, _| {
        let tabs = (1_u8..=12)
            .rev()
            .map(|n| Tab {
                id: [n; 16],
                name: format!("Build {n}"),
                resources: vec![ResourceId::local(u32::from(n))],
                active: n == 1,
                stacked: Vec::new(),
                locked: false,
            })
            .collect();
        d.connection.tabs.by_session.insert(1, tabs);
    });
    open(&mut rt);
    crate::test_support::drive::settle_animations(&mut rt);
    let pane = crate::ui::element(&rt, "phone-session-pane-@1");
    assert!(pane.visible[3] >= pane.rect[3] - 0.5, "{pane:?}");
}

#[test]
fn crowded_sessions_reveal_a_background_tab_heading_by_key() {
    let (_, mut rt) = crowded(SIZES[0]);
    let key = format!("{}-heading", tab_key(34));
    rt.update(|_, tx| {
        tx.scroll_into_view(key.clone());
        tx.instant();
    });
    settle_ticks(&mut rt);
    let heading = crate::ui::element(&rt, &key);
    assert!(heading.visible[3] >= heading.rect[3] - 0.5);
}

#[test]
fn crowded_sessions_search_by_background_tab_returns_only_its_panes() {
    for size in SIZES {
        let (client, mut rt) = crowded(size);
        rt.update(|d, tx| {
            d.phone.as_mut().unwrap().query.replace_text("Release 12");
            d.phone_search_edited(tx);
        });
        settle_ticks(&mut rt);
        assert_split(&rt, 12, 34, "Release 12");
        assert!(rt.find(&tab_key(36)).is_none());
        assert!(rt.find("phone-session-1").is_none());
        assert!(rt.find("phone-session-pane-@36").is_none());
        crate::test_support::assert_no_input(&client);
    }
}

#[test]
fn crowded_sessions_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    for size in SIZES {
        let (_, mut rt) = crowded(size);
        rt.set_srgb_blend(true);
        crate::test_support::drive::settle_animations(&mut rt);
        let pixels = crate::ui::offscreen_as_app(gpu, &mut rt, size);
        let (rgba, _) = pixels.as_chunks::<4>();
        assert!(rgba.iter().any(|pixel| pixel != &rgba[0]));
        let name = format!("crowded-sessions-{}", size.0);
        crate::test_support::snap::frame("navigation", &name, &rt, size, &pixels, &name);
    }
}
