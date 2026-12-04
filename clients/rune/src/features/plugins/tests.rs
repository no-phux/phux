//! The plugin surfaces: what a section resolves to, how widgets load and
//! update, and how both draw in a real window.

use std::time::Duration;

use phux_client_core::layout::{LayoutNode, SplitDir};
use phux_client_runtime::control::Event;
use phux_config::plugin::PluginWidgetSlot;
use phux_plugin::sidebar::SectionSpec;
use phux_plugin::widgets::{ConfiguredSurfaces, ConfiguredWidget, ExecCommand, WidgetKind};
use phux_protocol::ids::ResourceId;
use rune::{Env, Runtime};

use super::presentation::{Pane, project};
use super::surfaces::{Surfaces, Widget};
use crate::desk::{Desk, Tab};
use crate::test_support::server::{self, agent, pane, session};
use crate::test_support::{GALLERY, SCALE};

fn spec(title: &str, format: &str, rows: u8) -> SectionSpec {
    SectionSpec {
        title: title.to_owned(),
        format: format.to_owned(),
        rows,
    }
}

#[test]
fn a_terminal_rows_only_when_every_token_resolves() {
    let (one, two) = (ResourceId::local(1), ResourceId::local(2));
    let panes = [
        Pane {
            terminal: Some(&one),
            index: 0,
            window: "edit".to_owned(),
            title: Some("vim"),
            cwd: Some("~/src".to_owned()),
            ..Pane::default()
        },
        Pane {
            terminal: Some(&two),
            index: 1,
            window: "build".to_owned(),
            title: Some("  "),
            exit: Some(2),
            agent: Some("reviewer"),
            state: Some("working"),
            ..Pane::default()
        },
    ];
    let sections = project(
        &[
            spec("Titles", "{index}:{window} {title}", 3),
            spec("Exits", "{window} exit {exit}", 3),
            spec("Agents", "{agent} ({state}) in {cwd}", 3),
        ],
        &panes,
    );
    let rows = |at: usize| {
        sections[at]
            .rows
            .iter()
            .map(|row| (row.text.as_str(), row.terminal.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(rows(0), [("0:edit vim", Some(one))]);
    assert_eq!(rows(1), [("build exit 2", Some(two))]);
    assert!(rows(2).is_empty(), "no terminal has an agent and a cwd");
    assert_eq!(sections[2].reserved, 3);
}

#[test]
fn a_finished_command_is_the_exit_token() {
    let mut activities = crate::activity::Activities::default();
    let id = ResourceId::local(3);
    assert_eq!(activities.last_exit(&id), None);
    let finished = Event::CommandFinished {
        terminal_id: id.clone(),
        exit_code: Some(1),
    };
    activities.apply(&finished, std::slice::from_ref(&id));
    assert_eq!(activities.last_exit(&id), Some(1));
    assert_eq!(activities.exits(), 1);
    // The same code again is no change.
    activities.apply(&finished, std::slice::from_ref(&id));
    assert_eq!(activities.exits(), 1);
    activities.apply(&agent(3, "claude", "working"), &[]);
    assert_eq!(activities.agent_state(&id), Some("working"));

    // Only a declared section asks for the frame that redraws `{exit}`.
    let mut surfaces = Surfaces::at(std::path::PathBuf::new());
    assert!(!surfaces.exits_moved(activities.exits()));
    surfaces.sections = vec![spec("Exits", "{exit}", 1)];
    assert!(!surfaces.exits_moved(activities.exits()), "already seen");
    let again = Event::CommandFinished {
        terminal_id: id,
        exit_code: Some(0),
    };
    activities.apply(&again, &[]);
    assert!(surfaces.exits_moved(activities.exits()));
    assert!(!surfaces.exits_moved(activities.exits()));
}

fn widget(id: &str, slot: PluginWidgetSlot, kind: WidgetKind) -> ConfiguredWidget {
    ConfiguredWidget {
        plugin: "test.plugin".to_owned(),
        id: id.to_owned(),
        slot,
        kind,
    }
}

fn exec(script: &str) -> WidgetKind {
    WidgetKind::Exec {
        command: ExecCommand::new(
            vec!["/bin/sh".to_owned(), "-c".to_owned(), script.to_owned()],
            Duration::from_secs(1),
        ),
        parse_ansi: true,
    }
}

/// Pump `surfaces` until `done` holds, or fail after five seconds.
fn pump_until(surfaces: &mut Surfaces, done: impl Fn(&Surfaces) -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !done(surfaces) {
        assert!(
            std::time::Instant::now() < deadline,
            "the widgets never printed"
        );
        surfaces.pump(None);
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn widgets_read_left_first_and_draw_plain_text_from_their_processes() {
    let mut surfaces = Surfaces::at("/nonexistent/config.toml".into());
    let changed = surfaces.install(
        ConfiguredSurfaces {
            sidebar: vec![spec("Titles", "{title}", 2)],
            widgets: vec![
                widget(
                    "ok",
                    PluginWidgetSlot::Right,
                    exec("printf '\\033[32mok\\033[0m'"),
                ),
                widget(
                    "clock",
                    PluginWidgetSlot::Right,
                    WidgetKind::Other("time".into()),
                ),
                widget(
                    "label",
                    PluginWidgetSlot::Left,
                    WidgetKind::Text("\tCPU ".into()),
                ),
                widget("broken", PluginWidgetSlot::Center, exec("exit 9")),
                widget(
                    "missing",
                    PluginWidgetSlot::Right,
                    exec("/nonexistent/phux"),
                ),
            ],
        },
        None,
    );
    assert!(changed);
    let ids: Vec<&str> = surfaces.widgets.iter().map(|w| w.id.as_str()).collect();
    assert_eq!(
        ids,
        ["label", "broken", "ok", "missing"],
        "slot order, no `time`"
    );
    assert_eq!(surfaces.widgets[0].text, "CPU");
    pump_until(&mut surfaces, |s| s.widgets[2].text == "ok");
    // A run that printed nothing shows nothing; one that never started
    // keeps its (empty) last output.
    assert_eq!(surfaces.widgets[1].text, "");
    assert_eq!(surfaces.widgets[3].text, "");
    assert_eq!(surfaces.sections.len(), 1);
}

#[test]
fn a_reload_stops_the_old_commands() {
    let mut surfaces = Surfaces::at("/nonexistent/config.toml".into());
    let mark = std::env::temp_dir().join(format!("phux-rune-widget-{}", std::process::id()));
    let _ = std::fs::remove_file(&mark);
    let script = format!("printf x >> '{}'; printf run", mark.display());
    surfaces.install(
        ConfiguredSurfaces {
            sidebar: Vec::new(),
            widgets: vec![widget("w", PluginWidgetSlot::Right, exec(&script))],
        },
        None,
    );
    pump_until(&mut surfaces, |s| s.widgets[0].text == "run");
    assert!(surfaces.install(ConfiguredSurfaces::default(), None));
    assert!(surfaces.widgets.is_empty());
    // Past the old interval, the command has not run again.
    let runs = std::fs::read_to_string(&mark).unwrap_or_default().len();
    std::thread::sleep(Duration::from_millis(2_200));
    let later = std::fs::read_to_string(&mark).unwrap_or_default().len();
    let _ = std::fs::remove_file(&mark);
    assert_eq!(runs, later, "a dropped runner keeps running");
}

#[test]
fn surfaces_load_when_the_config_changes_and_not_before() {
    let dir = tempfile::tempdir().expect("tempdir");
    let config = dir.path().join("config.toml");
    std::fs::write(&config, "[[plugins]]\nmanifest = 'p/phux-plugin.toml'\n").expect("config");
    std::fs::create_dir(dir.path().join("p")).expect("plugin dir");
    std::fs::write(
        dir.path().join("p/phux-plugin.toml"),
        "id = \"t.s\"\nname = \"S\"\nversion = \"0.1.0\"\nmin_phux_version = \"0.0.2\"\n\
         [[sidebar]]\nid = \"t\"\ntitle = \"Titles\"\nformat = \"{title}\"\n\
         [[widgets]]\nid = \"v\"\nkind = \"text\"\nvalue = \"v1\"\n",
    )
    .expect("manifest");
    let mut surfaces = Surfaces::at(config);
    assert!(surfaces.due(0.0), "the first look loads");
    surfaces.load(None).expect("a worker");
    assert!(!surfaces.due(10.0), "not while a load is out");
    pump_until(&mut surfaces, |s| !s.sections.is_empty());
    assert_eq!(surfaces.sections[0].title, "Titles");
    assert_eq!(surfaces.widgets[0].text, "v1");
    assert!(!surfaces.due(20.0), "an unchanged config is not read again");
}

/// A window on session `phux`: two tabs over four terminals and one alone, agents and
/// exit codes in some, every plugin surface declared.
pub(in crate::features::plugins) fn window(dark: bool, size: (f32, f32)) -> Runtime<Desk> {
    let mut replica = crate::test_support::terminal::Replica::new(120, 40, 1);
    replica.feed("\x1b[2J\x1b[H$ cargo test --locked\r\n   Compiling phux-rune\r\n");
    let mut desk = crate::test_support::window();
    replica.show(&mut desk);
    desk.connection.layout = Some(LayoutNode::Split {
        dir: SplitDir::Horizontal,
        ratio: 0.55,
        left: Box::new(LayoutNode::Leaf(replica.terminal.clone())),
        right: Box::new(LayoutNode::Leaf(ResourceId::local(2))),
    });
    let work = session(1, "phux", 1);
    let names = [
        (
            "restyle the sidebar's plugin sections",
            "~/workspace/phux/clients/rune",
        ),
        ("review", "~/workspace/phux"),
        (
            "cargo test --locked --all-features",
            "~/workspace/phux/crates/phux-plugin",
        ),
        ("logs", "/var/log"),
        ("docs build", "~/workspace/phux/docs"),
    ];
    let panes: Vec<_> = (1..=5u32)
        .zip(names)
        .map(|(id, (title, cwd))| pane(id, &work, title, Some(cwd)))
        .collect();
    let mut topology = crate::desk::topology(vec![work], panes);
    server::terminal_resources(&mut topology);
    let tab = |id: u8, name: &str, resources: &[u32], active: bool| Tab {
        id: [id; 16],
        name: name.to_owned(),
        resources: resources.iter().copied().map(ResourceId::local).collect(),
        active,
        locked: false,
    };
    desk.connection.topology = Some(topology);
    desk.connection.tabs.list = vec![
        tab(1, "build", &[1, 2], true),
        tab(2, "review", &[3, 4], false),
        // Terminal 5 is in no tab: the sidebar draws it alone, and so do
        // the sections.
    ];
    desk.plugins.surfaces.sections = vec![
        // Fails for every terminal: none has both an agent and an exit code.
        spec("Agent exits", "{agent} exited {exit}", 2),
        spec("Where", "{window} · {title} in {cwd}", 3),
    ];
    desk.plugins.surfaces.widgets = vec![
        Widget {
            plugin: "com.example.usage".to_owned(),
            id: "plan".to_owned(),
            text: "Claude 42% · resets 3h".to_owned(),
        },
        Widget {
            plugin: "com.example.battery".to_owned(),
            id: "battery".to_owned(),
            text: "BAT 87%".to_owned(),
        },
        Widget {
            plugin: "com.example.broken".to_owned(),
            id: "broken".to_owned(),
            text: String::new(),
        },
    ];
    let mut rt = crate::test_support::runtime(desk, crate::ui::view, size, Env::new(dark, SCALE));
    rt.update(|d, _| {
        for event in [
            agent(1, "claude", "working"),
            agent(3, "codex", "blocked"),
            Event::CommandFinished {
                terminal_id: ResourceId::local(4),
                exit_code: Some(1),
            },
        ] {
            d.activities.apply(&event, &[]);
        }
    });
    crate::test_support::drive::settle(&mut rt);
    rt
}

fn shown_text(rt: &Runtime<Desk>, words: &str) -> bool {
    crate::ui::shows(rt, words)
}

#[test]
fn sections_and_widgets_draw_in_the_window() {
    let mut rt = window(true, GALLERY);
    let failing = crate::ui::element(&rt, "plugin-section-0-heading");
    assert_eq!(failing.label.as_deref(), Some("Agent exits"));
    assert!(
        shown_text(&rt, "none"),
        "a section no terminal resolves says so"
    );
    assert!(rt.find("plugin-section-0-row-0").is_none());
    // Five terminals resolve; three rows fit: two and `+3 more`.
    assert!(rt.find("plugin-section-1-row-0").is_some());
    assert!(rt.find("plugin-section-1-row-1").is_some());
    assert!(rt.find("plugin-section-1-row-2").is_none());
    assert!(shown_text(&rt, "+3 more"));
    let count = crate::ui::element(&rt, "plugin-section-1-count");
    assert_eq!(
        count.text.as_deref(),
        Some("5"),
        "the untabbed terminal counts"
    );
    let row = crate::ui::element(&rt, "plugin-section-1-row-0");
    assert!(row.focusable, "a resolved row is in reach of the keyboard");
    assert_eq!(
        row.label.as_deref(),
        Some("build · restyle the sidebar's plugin sections in ~/workspace/phux/clients/rune")
    );
    // Widgets with words draw in the title bar; the silent one does not.
    assert!(rt.find("plugin-widget-com.example.usage-plan").is_some());
    assert!(
        rt.find("plugin-widget-com.example.battery-battery")
            .is_some()
    );
    assert!(rt.find("plugin-widget-com.example.broken-broken").is_none());
    // A press shows the row's terminal.
    let (x, y) = rt.find("plugin-section-1-row-1").expect("the second row");
    rt.pointer_move(x, y);
    rt.frame(2.0);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(2.0);
    let wanted = rt.state.connection.wanted.as_ref().map(|(id, _)| id);
    let shown = rt.state.shown_resource();
    assert!(
        wanted == Some(&ResourceId::local(2)) || shown == Some(&ResourceId::local(2)),
        "the press asks for the row's terminal: wanted {wanted:?}, shown {shown:?}"
    );
}

#[test]
fn a_short_window_keeps_its_list_and_drops_the_sections() {
    let rt = window(true, (1100.0, 360.0));
    assert!(rt.find("plugin-sections").is_none());
    assert!(rt.find("plugin-widget-com.example.usage-plan").is_some());
}

/// The sections and widgets, light and dark: `plugins/*.png`.
#[test]
fn plugins_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    for (dark, mode) in [(true, "dark"), (false, "light")] {
        let mut rt = window(dark, GALLERY);
        server::paint(
            gpu,
            &mut rt,
            GALLERY,
            SCALE,
            "plugins",
            &format!("sidebar-{mode}"),
        );
        assert!(rt.find("plugin-sections").is_some(), "{mode}");
    }
}
