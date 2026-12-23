//! The sidebar's sessions by project: one open, one folded, and the rest under
//! the server's name. The agents of other sessions stand under this one's.

use super::*;
use crate::render::chrome::sidebar::{AgentFilter, HostFilter, RosterGroup};

pub(super) fn scenes() -> Vec<Scene> {
    let groups = Scene {
        name: "groups",
        over: Over::Groups { one_machine: false },
        strip: 20,
        size: (80, 26),
        ..PLAIN
    };
    vec![
        // The agents of one machine, on a strip with room to pad.
        Scene {
            name: "groups_edge",
            over: Over::Groups { one_machine: true },
            strip: 24,
            ..groups
        },
        // Too short for all of them.
        Scene {
            name: "groups_cut",
            size: (80, 15),
            ..groups
        },
        groups,
    ]
}

pub(super) fn sidebar(strip: &mut SidebarPainter, one_machine: bool) {
    roster(strip);
    strip.set_agents(agents());
    if one_machine {
        strip.set_agent_filter(AgentFilter {
            host: HostFilter::Host("edge".to_owned()),
            ..AgentFilter::default()
        });
    }
}

/// The agents `sidebar_zones::needs_you_queue` adds to this session's own two.
fn agents() -> Vec<AgentEntry> {
    let far = |session: &str, entry| AgentEntry {
        session: Some(session.to_owned()),
        ..entry
    };
    let read = AgentEntry {
        seen: true,
        ..agent(0, "scout", AgentMetaState::Done)
    };
    let asks = AgentEntry {
        attention: true,
        ..agent(0, "which one?", AgentMetaState::Working)
    };
    vec![
        agent(0, "codex", AgentMetaState::Blocked),
        agent(1, "claude", AgentMetaState::Working),
        far("home", read),
        far("site-b", asks),
        far("notes", agent(0, "druid", AgentMetaState::Done)),
        AgentEntry {
            host: Some("farm".to_owned()),
            attention: true,
            ..far("bard", agent(0, "bard", AgentMetaState::Working))
        },
        AgentEntry {
            host: Some("edge".to_owned()),
            ..far("wizard", agent(0, "wizard", AgentMetaState::Working))
        },
    ]
}

/// The rows as `sidebar_zones::group_roster` leaves them.
fn roster(strip: &mut SidebarPainter) {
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
        SessionRosterEntry {
            settled: 1,
            ..row("home", &None, false)
        },
        SessionRosterEntry {
            done_unvisited: 1,
            ..row("notes", &None, false)
        },
    ]);
}
