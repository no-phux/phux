//! Display-cadence, view-environment, and idle-rest hooks forwarded through
//! the feature registry so shell modules never import feature modules directly.

use rune::Cx;

use super::ALL;
use crate::desk::Desk;

pub(crate) fn set_display_hz(hz: f64) {
    for feature in ALL {
        feature.display_hz(hz);
    }
}

pub(crate) fn sync_view_env(desk: &Desk, reduced_motion: bool, cx: &Cx<Desk>) {
    for feature in ALL {
        feature.sync_view_env(desk, reduced_motion, cx);
    }
}

pub(crate) fn on_rest(desk: &mut Desk) -> bool {
    ALL.iter()
        .fold(false, |changed, feature| changed | feature.on_rest(desk))
}
