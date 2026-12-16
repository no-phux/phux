//! New is an action. Existing conversations are ordinary palette destinations.

use rune::Tx;

use super::{NEW, launchable, opted_out, start, target};
use crate::desk::Desk;
use crate::palette::{Item, Target};

pub(crate) fn items(desk: &Desk) -> Vec<Item> {
    if opted_out(desk) || !launchable(desk) {
        return Vec::new();
    }
    // A folder or host in the detail must never turn a session name into a launch.
    if desk.palette_mode == crate::palette::Mode::Sessions
        && !matches!(
            desk.palette_query.text.trim().to_ascii_lowercase().as_str(),
            "opencode" | "new opencode" | "new opencode session"
        )
    {
        return Vec::new();
    }
    let detail = target(desk).map_or_else(
        |_| "choose a session and folder first".to_owned(),
        |target| {
            format!(
                "{} · {} · {}",
                desk.machines.label(),
                target.name,
                target.cwd
            )
        },
    );
    vec![Item {
        title: "New OpenCode session".to_owned(),
        detail,
        kind: "create",
        target: Target::Feature(NEW.to_owned()),
    }]
}

pub(crate) fn palette_run(desk: &mut Desk, id: &str, _tx: &mut Tx) -> bool {
    if id != NEW {
        return false;
    }
    start(desk);
    true
}
