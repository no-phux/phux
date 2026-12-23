//! Frames the Blood client has to match cell for cell. The test compares what
//! this client draws with `blood/client/screen/golden_*_tests.blood`, which
//! the Blood tests read; `BLOOD_GOLDEN=write` rewrites those files.

use std::fmt::Write as _;
use std::time::UNIX_EPOCH;

use phux_client::agent_meta::AgentMetaState;
use phux_config::parse_with_defaults;

use phux_core::screen::{CellColor, RenderedFrame};
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::PaneUnseen;
use ratatui::buffer::Buffer;

use crate::attach::chrome_ctx::ChromeCtx;
use crate::attach::paint::{SidebarEdge, SidebarReservation};
use crate::attach::pane_state::{ExitMark, PaneSlot, published_test_state};
use crate::attach::rendered::{compose_full_frame_cells, overlay_buffer};
use crate::layout::{LayoutNode, LayoutState, SplitDir};
use crate::render::Theme;
use crate::render::chrome::dividers::compose_buffer as compose_divider_buffer;
use crate::render::chrome::sidebar::{AgentEntry, SessionRosterEntry, SidebarPainter};
use crate::render::chrome::status_bar::widgets::{
    CellStyle as WidgetStyle, WindowBadge, WindowInfo,
};
use crate::render::chrome::status_bar::{Notice, StatusBarPainter};
use crate::render::theme::{Depth, Outer};
use crate::test_util::window;

mod badges;
mod groups;
mod marks;
mod overlays;

type Outcome<T> = Result<T, Box<dyn std::error::Error>>;
/// Each frame's name and lines.
type Frames = Vec<(&'static str, Vec<String>)>;

/// Where the Blood client keeps its copy.
fn dir() -> Outcome<std::path::PathBuf> {
    let root = std::env::var_os("CARGO_MANIFEST_DIR").ok_or("no CARGO_MANIFEST_DIR")?;
    Ok(std::path::Path::new(&root).join("../../blood/client/screen"))
}

/// The shipped bar, with fixed words where the clock stands.
const CONFIG: &str = r#"
[status]
right = [
  { kind = "session-name", min-cols = 65, style = { fg = "theme.dim" } },
  { kind = "time", format = " noon ", min-cols = 65, style = { fg = "theme.dim" } },
  { kind = "button", label = "+ session", action = "new-session", min-cols = 65, style = { fg = "theme.dim" } },
  { kind = "switch", max-cols = 64, chip = { fg = "theme.accent", bold = true } },
]
"#;

const LEFT: &[u8] =
    b"$ ls\r\n\x1b[1;34msrc\x1b[0m  \x1b[4mREADME\x1b[0m  \x1b[48;2;40;40;90mtall\x1b[0m\r\n$ ";
const RIGHT: &[u8] =
    "\x1b[31mred\x1b[0m \x1b[7mflip\x1b[0m \u{65e5}\u{672c}\r\ne\u{301} \u{1f980}!\r\n\x1b[2mfaint\x1b[0m> ".as_bytes();
/// A colour that runs on past the pane's edge, with a wide character across it.
const WIDE: &[u8] = "\x1b[44m012345678901234567890123456\u{65e5}\u{672c}".as_bytes();

const THEME: &str = r##"background = "#0b0e14"
foreground = "#c9d1d9"
color0 = "#1b1f27"
red = "#ff6b6b"
color2 = "#7ee787"
yellow = "#f2cc60"
blue = "#5e9cff"
purple = "#d2a8ff"
cyan = "#56d4dd"
color8 = "#6e7681"
selection_background = "#264f78"
"##;

struct Scene {
    name: &'static str,
    size: (u16, u16),
    /// The strip's columns; 3 is the rail, 0 none.
    strip: u16,
    depth: Depth,
    third: bool,
    exited: bool,
    pending: bool,
    notice: Option<&'static str>,
    ground: Ground,
    over: Over,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ground {
    Dark,
    /// On a light background.
    Light,
    /// Under the theme file [`THEME`].
    Themed,
    /// The sidebar on the right and the bar at the bottom.
    Mirrored,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Over {
    Nothing,
    Copy,
    Numbers,
    /// Held by another client, stopped, and typed into by others.
    Held,
    /// Agents in the other session, and what plugins add to the sidebar.
    Peers,
    /// Sessions of the same project together.
    Groups,
    /// Commands' output and an exit code in the bar.
    Feeds,
    /// A command that failed in a box over the panes.
    Popup,
    /// The machine of the focused pane does not answer.
    Down,
    /// The whole bar as an alarm. The words are the Blood client's: this
    /// client ends when its server does.
    Alarm,
}

const PLAIN: Scene = Scene {
    name: "",
    size: (80, 12),
    strip: 0,
    depth: Depth::TrueColor,
    third: false,
    exited: false,
    pending: false,
    notice: None,
    ground: Ground::Dark,
    over: Over::Nothing,
};

fn scenes() -> Vec<Scene> {
    vec![
        Scene {
            name: "sidebar",
            strip: 20,
            ..PLAIN
        },
        Scene {
            name: "rail",
            strip: 3,
            third: true,
            ..PLAIN
        },
        Scene {
            name: "exited",
            exited: true,
            size: (100, 9),
            ..PLAIN
        },
        Scene {
            name: "narrow",
            size: (44, 9),
            depth: Depth::Ansi256,
            ..PLAIN
        },
        Scene {
            name: "mono",
            size: (70, 8),
            depth: Depth::Mono,
            notice: Some("copied"),
            ..PLAIN
        },
        Scene {
            name: "pending",
            size: (70, 14),
            third: true,
            depth: Depth::Ansi16,
            pending: true,
            ..PLAIN
        },
    ]
}

fn more_scenes() -> Vec<Scene> {
    vec![
        Scene {
            name: "light",
            ground: Ground::Light,
            strip: 20,
            ..PLAIN
        },
        Scene {
            name: "themed",
            ground: Ground::Themed,
            strip: 20,
            ..PLAIN
        },
        Scene {
            name: "mirrored",
            ground: Ground::Mirrored,
            strip: 20,
            third: true,
            ..PLAIN
        },
    ]
}

fn marked_scenes() -> Vec<Scene> {
    vec![
        Scene {
            name: "copying",
            over: Over::Copy,
            size: (100, 8),
            ..PLAIN
        },
        Scene {
            name: "numbers",
            over: Over::Numbers,
            third: true,
            size: (60, 9),
            ..PLAIN
        },
        Scene {
            name: "alarm",
            over: Over::Alarm,
            size: (60, 6),
            ..PLAIN
        },
        Scene {
            name: "held",
            over: Over::Held,
            third: true,
            size: (110, 9),
            ..PLAIN
        },
        Scene {
            name: "peers",
            over: Over::Peers,
            strip: 20,
            size: (80, 24),
            ..PLAIN
        },
        Scene {
            name: "feeds",
            over: Over::Feeds,
            size: (110, 6),
            ..PLAIN
        },
        Scene {
            name: "down",
            over: Over::Down,
            size: (80, 6),
            ..PLAIN
        },
    ]
}

const POPUP: Scene = Scene {
    name: "popup",
    over: Over::Popup,
    size: (80, 16),
    ..PLAIN
};

fn tree(third: bool, over: Over) -> LayoutNode {
    let leaf = |n| Box::new(LayoutNode::Leaf(badges::id(n, over)));
    let right = if third {
        Box::new(LayoutNode::Split {
            dir: SplitDir::Vertical,
            ratio: 0.5,
            left: leaf(2),
            right: leaf(3),
        })
    } else {
        leaf(2)
    };
    LayoutNode::Split {
        dir: SplitDir::Horizontal,
        ratio: 0.5,
        left: leaf(1),
        right,
    }
}

fn agent(leaf: usize, name: &str, state: AgentMetaState) -> AgentEntry {
    AgentEntry {
        session: None,
        session_id: None,
        resource: None,
        window: 1,
        window_name: "logs".to_owned(),
        pane: Some(leaf),
        name: name.to_owned(),
        state,
        attention: state == AgentMetaState::Blocked,
        host: None,
        seen: false,
        unseen: None,
    }
}

/// The second tab's focused pane holds an agent that waits for an answer.
fn badge(theme: &Theme) -> WindowBadge {
    let badge = crate::render::chrome::agent_badge(theme, AgentMetaState::Blocked, true, false);
    WindowBadge {
        glyph: badge.glyph.to_owned(),
        style: WidgetStyle {
            fg: Some(crate::render::theme::color_to_string(badge.color)),
            bold: badge.emphatic,
            ..WidgetStyle::default()
        },
    }
}

/// The bar and the sidebar, told what the driver would tell them.
fn painters(scene: &Scene, theme: &Theme) -> Outcome<(StatusBarPainter, SidebarPainter)> {
    let text = if scene.over == Over::Feeds {
        CONFIG.replace("right = [", badges::FEEDS)
    } else if scene.ground == Ground::Mirrored {
        CONFIG.replace("[status]", "[status]\nposition = \"bottom\"")
    } else {
        CONFIG.to_owned()
    };
    let config = parse_with_defaults(&text, std::path::Path::new("golden.toml"))?;
    let branch = |name: &str| (scene.over == Over::Peers).then(|| name.to_owned());
    let unseen = |mark| (scene.over == Over::Peers).then_some(mark);
    let windows = vec![
        WindowInfo {
            branch: branch("main"),
            unseen: unseen(PaneUnseen::Bell),
            exited: scene.exited.then(|| "3".to_owned()),
            ..window("edit", true)
        },
        WindowInfo {
            branch: branch("too-long-for-it"),
            unseen: unseen(PaneUnseen::Finished),
            attention: true,
            badge: Some(badge(theme)),
            ..window("logs", false)
        },
    ];
    let mut bar = if scene.over == Over::Alarm {
        StatusBarPainter::error_line("lost the server: closed · trying again (2)")
    } else {
        crate::settings::compose_status_bar(&config, &[])?.ok_or("no bar")?
    };
    if scene.over == Over::Feeds {
        badges::feed(&mut bar);
    }
    bar.set_theme(theme);
    bar.set_windows(windows.clone());
    bar.set_needs_you(1);
    bar.set_prefix_pending(scene.pending);
    if let Some(text) = scene.notice {
        bar.set_notice(Notice::info(text), std::time::Instant::now());
    }
    let mut strip = SidebarPainter::new(*theme);
    strip.set_windows(windows);
    strip.set_agents(vec![
        AgentEntry {
            unseen: unseen(PaneUnseen::Output),
            ..agent(0, "codex", AgentMetaState::Blocked)
        },
        AgentEntry {
            unseen: unseen(PaneUnseen::Finished),
            ..agent(1, "claude", AgentMetaState::Working)
        },
    ]);
    strip.set_roster(
        [("work", true), ("home", false)]
            .map(|(name, active)| SessionRosterEntry {
                name: name.to_owned(),
                active,
                selectable: true,
                blocked: match (scene.over, active) {
                    (Over::Peers, false) => 2,
                    _ => usize::from(active),
                },
                done_unvisited: usize::from(scene.over == Over::Peers && !active),
                ..SessionRosterEntry::default()
            })
            .to_vec(),
    );
    if scene.over == Over::Peers {
        badges::peers(&mut strip);
    } else if scene.over == Over::Groups {
        groups::roster(&mut strip);
        strip.set_agents(groups::agents());
    }
    Ok((bar, strip))
}

fn theme(scene: &Scene) -> Outcome<Theme> {
    let outer = Outer {
        depth: scene.depth,
        background: (scene.ground == Ground::Light).then(|| {
            phux_design::Roles::house(phux_design::Mode::Light)
                .layer
                .ground
                .rgb()
        }),
        ..Outer::default()
    };
    if scene.ground == Ground::Themed {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("colors.toml");
        std::fs::write(&file, THEME)?;
        let colors = phux_config::theme::load_file(&file)?;
        Ok(Theme::from_colors_in(&colors, &outer))
    } else {
        Ok(Theme::house(&outer))
    }
}

fn frame(scene: &Scene) -> Outcome<RenderedFrame> {
    let theme = theme(scene)?;
    let layout = LayoutState {
        tree: Some(tree(scene.third, scene.over)),
        // A popup takes the focus from the panes.
        focus: Some(badges::id(
            if scene.over == Over::Popup { 9 } else { 2 },
            scene.over,
        )),
    };
    let sidebar = (scene.strip > 0).then_some(SidebarReservation {
        edge: if scene.ground == Ground::Mirrored {
            SidebarEdge::Right
        } else {
            SidebarEdge::Left
        },
        width: scene.strip,
    });
    let position = if scene.ground == Ground::Mirrored {
        crate::render::chrome::status_bar::Position::Bottom
    } else {
        crate::render::chrome::status_bar::Position::Top
    };
    let content = crate::attach::paint::content_rect(scene.size, Some(position), sidebar);
    let rects = crate::attach::multi_pane::compute_layout_in(&layout, content, scene.size).rects;
    let ids: Vec<_> = (1..=if scene.third { 3 } else { 2 })
        .map(|n| badges::id(n, scene.over))
        .collect();
    let entries: Vec<_> = ids
        .iter()
        .zip([LEFT, RIGHT, WIDE])
        .map(|(id, bytes)| (id, rects[id].w, rects[id].h, bytes))
        .collect();
    let (kernel, _, mut panes) = published_test_state(&entries);
    panes.get_mut(&ids[0]).ok_or("no pane")?.foreground = Some("zsh".to_owned());
    panes.get_mut(&ids[1]).ok_or("no pane")?.foreground = Some("nvim".to_owned());
    for slot in panes.values_mut() {
        slot.cwd = Some("/srv/app".to_owned());
    }
    if scene.exited {
        panes.get_mut(&ids[1]).ok_or("no pane")?.exited = Some(ExitMark {
            status: Some(3),
            signal: None,
        });
        panes.get_mut(&ids[1]).ok_or("no pane")?.ran =
            Some(std::time::Duration::from_millis(4_240));
    }

    let (mut bar, mut strip) = painters(scene, &theme)?;
    if scene.over != Over::Alarm {
        badges::dress(scene.over, &mut panes, &mut bar)?;
    }
    let chrome = ChromeCtx {
        sidebar,
        status_bar: Some(&mut bar),
        sidebar_painter: sidebar.is_some().then_some(&mut strip),
        theme: &theme,
        ..ChromeCtx::bare(scene.size, "work")
    };
    let mut frame = compose_full_frame_cells(
        &chrome,
        &layout,
        &mut panes,
        &kernel,
        layout.focus.as_ref(),
        UNIX_EPOCH,
    );
    // A snapshot leaves out two things the screen has: the ground under the
    // blanks around a title, and that an ended pane shows no cursor.
    let multi = crate::attach::multi_pane::compute_layout_in(&layout, content, scene.size);
    let rail = crate::attach::paint::content_layout(scene.size, Some(position), sidebar).rail;
    let lines =
        compose_divider_buffer(&multi, content, rail, layout.focus.as_ref(), &theme, |id| {
            crate::attach::pane_state::pane_label(&kernel, &panes, id)
        });
    overlay_buffer(&mut frame, &lines, (0, 0), false);
    if scene.exited {
        frame.cursor = None;
    }
    match scene.over {
        Over::Copy => {
            let slot = panes.get_mut(&ids[1]).ok_or("no pane")?;
            let place = (&ids[1], multi.rects[&ids[1]], content);
            marks::copy(&mut frame, &kernel, slot, place, &theme)?;
        }
        Over::Numbers => {
            let rects: Vec<_> = ids.iter().map(|id| multi.rects[id]).collect();
            marks::numbers(&mut frame, &rects, &theme)?;
        }
        Over::Popup => marks::popup(&mut frame, content, &theme)?,
        Over::Nothing
        | Over::Alarm
        | Over::Held
        | Over::Down
        | Over::Peers
        | Over::Groups
        | Over::Feeds => {}
    }
    Ok(frame)
}

fn color(c: CellColor) -> String {
    match c {
        CellColor::Default => "-".to_owned(),
        CellColor::Palette { index } => index.to_string(),
        CellColor::Rgb { r, g, b } => format!("{r:02x}{g:02x}{b:02x}"),
    }
}

/// `fg/bg/attributes`. A blank shows no foreground, so it has none here.
fn style(cell: &phux_core::screen::RenderedCell) -> String {
    let s = &cell.style;
    let mut out = String::new();
    let hidden = cell.grapheme.trim().is_empty() && !s.inverse && !s.underline;
    out.push_str(&if hidden { "-".to_owned() } else { color(s.fg) });
    let _ = write!(out, "/{}/", color(s.bg));
    for (on, letter) in [
        (s.bold && !hidden, 'b'),
        (s.faint && !hidden, 'f'),
        (s.italic && !hidden, 'i'),
        (s.underline, 'u'),
        (s.inverse, 'r'),
    ] {
        if on {
            out.push(letter);
        }
    }
    out
}

/// One line of text for each row, then one of its styles as `column style`.
fn lines(frame: &RenderedFrame) -> Vec<String> {
    let cursor = frame
        .cursor
        .as_ref()
        .map_or_else(|| "none".to_owned(), |c| format!("{} {}", c.x, c.y));
    let mut out = vec![format!("{} {} cursor {cursor}", frame.cols, frame.rows)];
    for y in 0..frame.rows {
        let (mut text, mut styles, mut last) = (String::new(), String::new(), String::new());
        // Chrome keeps a blank under the right half of a wide character.
        let mut covered = false;
        for x in 0..frame.cols {
            let Some(cell) = frame.cell(y, x) else {
                continue;
            };
            if std::mem::take(&mut covered) {
                continue;
            }
            covered = crate::render::display_width(&cell.grapheme) > 1;
            text.push_str(&cell.grapheme);
            let now = style(cell);
            if cell.grapheme.is_empty() || now == last {
                continue;
            }
            let _ = write!(styles, "{x} {now} ");
            last = now;
        }
        out.push(text);
        out.push(styles.trim_end().to_owned());
    }
    out
}

/// A Blood source file with one function for each frame.
fn source(frames: Frames) -> String {
    let mut out = String::from(
        "/// Frames as the Rust client draws them, written by its test `attach::driver::golden`\n\
         /// (`BLOOD_GOLDEN=write`). Do not edit.\n\
         namespace bphux.screen\n",
    );
    for (name, lines) in frames {
        let _ = write!(out, "\nfn golden_{name}() -> Vec<str> {{\n    [\n");
        for line in lines {
            out.push_str("        \"");
            for c in line.chars() {
                match c {
                    '\\' | '"' => out.extend(['\\', c]),
                    // Emoji, which this repository keeps out of its files.
                    '\u{1f000}'.. => {
                        let _ = write!(out, "\\u{{{:x}}}", u32::from(c));
                    }
                    _ => out.push(c),
                }
            }
            out.push_str("\",\n");
        }
        out.push_str("    ]\n}\n");
    }
    out
}

#[test]
fn the_blood_client_is_given_these_frames() -> Outcome<()> {
    let drawn = |scenes: Vec<Scene>| -> Outcome<Frames> {
        scenes
            .iter()
            .map(|s| Ok((s.name, lines(&frame(s)?))))
            .collect()
    };
    for (file, now) in [
        ("golden_data_tests.blood", source(drawn(scenes())?)),
        ("golden_more_tests.blood", source(drawn(more_scenes())?)),
        ("golden_marks_tests.blood", source(drawn(marked_scenes())?)),
        (
            "golden_groups_tests.blood",
            source(drawn(groups::scenes())?),
        ),
        ("golden_keys_tests.blood", source(overlays::keys()?)),
        ("golden_places_tests.blood", source(overlays::places()?)),
        ("golden_boxes_tests.blood", source(overlays::boxes()?)),
        (
            "golden_asks_tests.blood",
            source([drawn(vec![POPUP])?, overlays::asks()?].concat()),
        ),
    ] {
        let path = dir()?.join(file);
        if std::env::var_os("BLOOD_GOLDEN").is_some_and(|v| v == "write") {
            std::fs::write(&path, &now)?;
        }
        let held = std::fs::read_to_string(&path)?;
        assert!(
            held == now,
            "this client draws other frames than {file} holds. If that is meant, run the test \
             with BLOOD_GOLDEN=write, then `blood test screen/` in blood/client."
        );
    }
    Ok(())
}
