//! What pane titles and the bar say about who holds a pane, who typed in it,
//! and whether it can be reached.

use std::time::{Duration, Instant};

use phux_protocol::ids::ClientId;
use phux_protocol::wire::frame::ResourceLifecycle;

use super::*;
use crate::attach::driver::chrome::supervisory_badge;
use crate::attach::pane_state::InputOrigin;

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
) {
    let typed = |label: &str, ago| {
        Some(InputOrigin {
            label: label.to_owned(),
            since: Instant::now()
                .checked_sub(Duration::from_millis(ago))
                .expect("time"),
        })
    };
    let slot = panes.get_mut(&id(2, over)).expect("focused");
    match over {
        Over::Held => {
            slot.lifecycle = ResourceLifecycle::Frozen;
            slot.input_holder = Some(ClientId::new(9));
            slot.history_degraded = true;
            slot.input_origin = typed("claude", 0);
            let faded = panes.get_mut(&id(3, over)).expect("third");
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
}
