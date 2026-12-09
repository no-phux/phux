//! Small details the server fills in after the fact: a split pane's
//! header names it once the pane's details arrive, crossfading over its
//! stand-in rather than popping from a raw id.

use phux_protocol::ids::ResourceId;
use rune::motion_gate::{AllowRow, Job, Recording};

use super::{Stage, cell};

pub(super) fn cells() -> Vec<(String, Job)> {
    vec![cell("panes/title-arrives", title_arrives)]
}

pub(super) fn allow() -> Vec<AllowRow> {
    vec![
        AllowRow::new(
            "jerk",
            "split-[]/pane-@1",
            "panes/title-arrives",
            "the split that brings the stand-in moves the stage on the press \
             springs (`motion::stage`), as `panes/split-arrives` does \
             (`panes::allow`): the pane halving sets off faster than the jerk \
             step allows",
        )
        .max(5),
    ]
}

/// A split arrives before its new pane is described, as a pane the server
/// has only just made: the pane's header holds its place with a stand-in,
/// then the server's description names it. The sidebar is folded away:
/// this cell watches the header, not the list's own rows.
fn title_arrives() -> Recording {
    let held = ResourceId::local(2);
    let mut s = Stage::with(true, |d| {
        d.set_sidebar_open(false);
        d.connection.layout = Some(super::panes::one());
    });
    s.arrive(
        move |d| {
            if let Some(topology) = d.connection.topology.as_mut() {
                topology.resources.retain(|r| r.id != held);
            }
            d.connection.layout = Some(super::panes::two(0.5));
        },
        0.8,
    )
    .arrive(
        |d| {
            if let Some(topology) = d.connection.topology.as_mut() {
                crate::test_support::server::terminal_resources(topology);
            }
        },
        1.0,
    );
    s.done()
}
