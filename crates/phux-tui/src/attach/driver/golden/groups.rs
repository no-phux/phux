//! The sidebar's sessions by project: one open, one folded, and the rest under
//! the server's name.

use super::*;
use crate::render::chrome::sidebar::RosterGroup;

pub(super) fn scenes() -> Vec<Scene> {
    let groups = Scene {
        name: "groups",
        over: Over::Groups,
        strip: 20,
        size: (80, 26),
        ..PLAIN
    };
    vec![
        // Too short for all of them.
        Scene {
            name: "groups_cut",
            size: (80, 15),
            ..groups
        },
        groups,
    ]
}

/// The rows as `sidebar_zones::group_roster` leaves them.
pub(super) fn roster(strip: &mut SidebarPainter) {
    let group = |key: &str, name: &str, collapsed, needs_you, hidden| {
        Some(RosterGroup {
            key: key.to_owned(),
            name: name.to_owned(),
            collapsed,
            needs_you,
            hidden,
        })
    };
    let phux = group("x/phux", "phux", false, 1, 0);
    let site = group("x/site", "a site with a long name", true, 2, 1);
    let row = |name: &str, group: &Option<RosterGroup>, linked| SessionRosterEntry {
        name: name.to_owned(),
        host: "this server".to_owned(),
        selectable: true,
        group: group.clone(),
        linked,
        ..SessionRosterEntry::default()
    };
    strip.set_roster(vec![
        SessionRosterEntry {
            active: true,
            blocked: 1,
            ..row("work", &phux, false)
        },
        SessionRosterEntry {
            done_unvisited: 1,
            ..row("a feature with a long name", &phux, true)
        },
        row("site", &site, false),
        SessionRosterEntry {
            blocked: 2,
            ..row("site-b", &site, true)
        },
        row("home", &None, false),
        row("notes", &None, false),
    ]);
}
