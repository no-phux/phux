//! What pane titles and the bar say about who holds a pane, who typed in it,
//! and whether it can be reached.

use std::time::{Duration, Instant};

use phux_protocol::ids::ClientId;
use phux_protocol::wire::frame::ResourceLifecycle;

use super::*;
use crate::attach::driver::chrome::supervisory_badge;
use crate::attach::pane_state::InputOrigin;
use crate::render::chrome::sidebar_sections::{PluginSection, PluginSectionRow};

/// The panes' ids: a machine called `edge` runs the first in one scene and the
/// focused one in the other.
pub(super) fn id(n: u32, over: Over) -> ResourceId {
    match (n, over) {
        (1, Over::Held) | (2, Over::Down) => ResourceId::satellite("edge", n),
        _ => ResourceId::local(n),
    }
}

pub(super) fn dress(
    over: Over,
    panes: &mut std::collections::HashMap<ResourceId, PaneSlot>,
    bar: &mut StatusBarPainter,
) -> Outcome<()> {
    let typed = |label: &str, ago| {
        let since = Instant::now().checked_sub(Duration::from_millis(ago));
        since.map(|since| InputOrigin {
            label: label.to_owned(),
            since,
        })
    };
    let slot = panes.get_mut(&id(2, over)).ok_or("no focused pane")?;
    match over {
        Over::Held => {
            slot.lifecycle = ResourceLifecycle::Frozen;
            slot.input_holder = Some(ClientId::new(9));
            slot.history_degraded = true;
            slot.input_origin = typed("claude", 0);
            let faded = panes.get_mut(&id(3, over)).ok_or("no third pane")?;
            faded.input_origin = typed("bob", 1_000);
        }
        Over::Down => slot.satellite_down = true,
        _ => {}
    }
    bar.set_supervisory(supervisory_badge(
        panes,
        Some(&id(2, over)),
        Some(ClientId::new(1)),
    ));
    Ok(())
}

/// Three sections, the last too tall to fit.
pub(super) fn peers(strip: &mut SidebarPainter) {
    let section = |title: &str, rows, texts: &[&str]| PluginSection {
        title: title.to_owned(),
        rows,
        entries: texts
            .iter()
            .map(|text| PluginSectionRow {
                text: (*text).to_owned(),
                window: 0,
                pane: 0,
            })
            .collect(),
    };
    strip.set_plugin_sections(vec![
        section(
            "Branches",
            2,
            &["main", "a branch with a long name", "docs"],
        ),
        section("Checks", 2, &[]),
        section("No room", 9, &[]),
    ]);
}

pub(super) const FEEDS: &str = r#"right = [
  { kind = "exit", format = "[{code}] ", style = { fg = "theme.error" } },
  { kind = "exec", command = "status", style = { fg = "theme.dim", italic = true } },
  { kind = "exec", command = ["raw"], interval = "2m", parse-ansi = false },
"#;

/// Output with escapes that would redraw the screen if they got through.
pub(super) fn feed(bar: &mut StatusBarPainter) {
    bar.set_last_exit(Some(-1));
    let outputs = [
        "\x1b[1;32mok\x1b[0m plain \x1b]0;evil\x07\x1b[2Jx\x1b[38;5;208;48;2;10;20;30mfar\x07\nsecond line",
        " \x1b[31mred\x1b(B \u{65e5}\u{672c} ",
    ];
    for (feed, output) in bar.exec_feeds().iter().zip(outputs) {
        feed.apply_output(output);
    }
}
