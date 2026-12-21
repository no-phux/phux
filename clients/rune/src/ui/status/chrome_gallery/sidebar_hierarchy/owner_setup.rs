//! A day's real setup on one Mac: several local sessions of shells, an
//! `OpenCode` that needs you and a Claude Code at work, no other machine.
//! The sidebar reads as two levels (a quiet session label over one-line
//! rows led by app tiles), with no machine or project heading.
use super::*;

/// The sessions and their terminals: shells, two agents and an empty one.
fn setup() -> phux_client_runtime::control::Topology {
    let phux = session(1, "phux", 1);
    let upstream = session(2, "rune-upstream", 2);
    let tamu = session(3, "tamu", 3);
    let backstage = session(4, "new backstage", 4);
    let empty = session(5, "default", 5);
    let shell = |id, home, cwd| pane(id, home, "zsh", Some(cwd));
    let panes = vec![
        shell(1, &phux, "~/workspace/no-phux/phux"),
        pane(2, &phux, "Claude Code", Some("~/workspace/no-phux/phux")),
        pane(3, &upstream, "OpenCode", Some("~/workspace/rune")),
        shell(4, &tamu, "~/tamu-ai-workspaces"),
        pane(
            5,
            &tamu,
            "Evaluate replacing Playwright",
            Some("~/tamu-ai-workspaces"),
        ),
        shell(6, &backstage, "~/workspace/backstage"),
    ];
    let mut topology = crate::desk::topology(vec![phux, upstream, tamu, backstage, empty], panes);
    server::terminal_resources(&mut topology);
    topology
}

fn owner_window(dark: bool, mode: &str) -> Runtime<Desk> {
    let mut replica = crate::test_support::terminal::Replica::new(120, 40, 1);
    replica.feed("\x1b[2J\x1b[H~/workspace/no-phux/phux main\r\n> ");
    let mut desk = replica.window();
    desk.connection.shown = Some(replica.shown());
    desk.connection.layout = Some(LayoutNode::Leaf(replica.terminal));
    desk.connection.topology = Some(setup());
    desk.connection.status = phux_client_runtime::control::Status::Attached;
    desk.sidebar_open = true;
    desk.sidebar_peek = true;
    for (id, kind, state) in [
        (2, "claude", "working"),
        (3, "opencode", "blocked"),
        (5, "claude", "done"),
    ] {
        desk.activities.apply(&agent(id, kind, state), &[]);
    }
    if mode == "large" {
        desk.set_interface_size(Some(140));
    }
    let mut rt = crate::test_support::runtime(
        desk,
        crate::ui::view,
        (1100.0, 720.0),
        Env::new(dark, SCALE),
    );
    rt.set_system_reduced_motion(true);
    rt.set_titlebar_inset(crate::DESKTOP_CHROME.titlebar_inset());
    if mode == "forced" {
        rt.set_system_contrast(Some(crate::test_support::visual::forced_colors(dark)));
    }
    crate::test_support::drive::settle(&mut rt);
    assert!(rt.state.sidebar_shown());
    rt
}

/// The text of every element under the sidebar's list.
fn listed(rt: &Runtime<Desk>) -> Vec<String> {
    (rt.elements().into_iter())
        .filter(|e| e.path.contains("/sidebar-list/"))
        .filter_map(|e| e.text)
        .collect()
}

#[test]
fn one_machine_lists_its_sessions_as_labels_over_one_line_rows() {
    let rt = owner_window(true, "normal");
    let words = listed(&rt);
    for absent in ["This Mac", "phux · ", "Projects"] {
        assert!(
            !words.iter().any(|w| w.starts_with(absent)),
            "{absent} heads the list: {words:?}"
        );
    }
    // Every row is one line: its detail shares the title's line.
    for id in 1..=6 {
        let row = crate::ui::element(
            &rt,
            &crate::ui::element_keys::sidebar_row(&ResourceId::local(id)),
        );
        // The comfortable list's row (`tokens::List`).
        let least = phux_design::tokens::SPACE.s8;
        assert!(
            (row.rect[3] - least).abs() < 0.5,
            "row @{id} stands {} tall, not one {least} point line",
            row.rect[3]
        );
    }
    // A place says where, by whole components, unless its leaf only
    // repeats the session's name (`phux` in `phux`).
    assert!(
        words.iter().any(|w| w == "~/workspace/backstage"),
        "new backstage's place: {words:?}"
    );
    assert!(
        !words.iter().any(|w| w.ends_with("/phux")),
        "phux's own folder is its name: {words:?}"
    );
    assert!(words.iter().any(|w| w == "needs you"));
    // The tile wears the program, and its state is still spoken.
    assert!(rt.find("identity-app-tile").is_some());
    for word in ["needs you", "working", "done"] {
        assert!(
            (rt.elements().iter()).any(|e| e.label.as_deref() == Some(word)),
            "the {word} badge is named"
        );
    }
}

#[test]
fn work_sidebar_visual_review_frames() {
    use phux_config_core::views::{Level, Order};
    let gpu = crate::test_support::gpu();
    let mut rt = owner_window(true, "normal");
    rt.update(|d, _| {
        d.views.spec.title = Some("Work".into());
        d.views.spec.group = vec![Level::Project, Level::Session];
        d.views.spec.order = Order::Attention;
        d.views.spec.merge_single = true;
        d.views.spec.detail = true;
    });
    let format = rune::render::OFFSCREEN_FORMAT.remove_srgb_suffix();
    let mut renderer = rune::render::Renderer::new(&gpu.device, format);
    renderer.set_srgb_blend(true);
    let capture = |renderer: &mut rune::render::Renderer, rt: &mut Runtime<Desk>, name| {
        super::super::sidebar_focus::capture(gpu, renderer, rt, (1100, 720), name);
    };
    capture(&mut renderer, &mut rt, "work-sidebar-rest");
    let key = crate::ui::element_keys::sidebar_row(&ResourceId::local(3));
    let before = crate::ui::element(&rt, &key).rect;
    let (x, y) = rt.find(&key).unwrap();
    rt.pointer_move(x, y);
    capture(&mut renderer, &mut rt, "work-sidebar-hover");
    assert_eq!(crate::ui::element(&rt, &key).rect, before);
}

#[test]
fn sidebar_hierarchy_owner_setup_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    for (dark, theme) in [(true, "dark"), (false, "light")] {
        for mode in ["normal", "large", "forced"] {
            let mut rt = owner_window(dark, mode);
            let format = rune::render::OFFSCREEN_FORMAT.remove_srgb_suffix();
            let mut renderer = rune::render::Renderer::new(&gpu.device, format);
            renderer.set_srgb_blend(true);
            let name = format!("sidebar-hierarchy-owner-setup-{theme}-{mode}-1100x720-2x");
            super::super::sidebar_focus::capture(gpu, &mut renderer, &mut rt, (1100, 720), &name);
        }
    }
}
