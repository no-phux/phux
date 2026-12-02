//! The kitchen view on the Desk: the fleet as chefs. The scene is
//! `crate::kitchen`; the painter is `ui::kitchen`. The shared ways in and
//! out are `desk::scene_host`.

use super::Desk;
use super::scene_host::{FleetScene, SceneHost};
use super::surfaces::Playground;
use crate::kitchen;
use crate::playground::LayoutCache;

pub(crate) type Kitchen = SceneHost<kitchen::Kitchen>;

#[derive(Debug, Default)]
pub struct Backdrop {
    /// The room's static paint, once per layout.
    pub room: LayoutCache<rune::Shape>,
    /// The night's darkness, redrawn each frame while it's dark.
    pub mask: rune::Pixels,
}

/// Machines as lines in a fixed order, so a line never swaps places when an
/// agent there starts needing you; every agent the galaxy knows of as a chef.
impl FleetScene for kitchen::Kitchen {
    type Backdrop = Backdrop;
    const PLAYGROUND: Playground = Playground::Kitchen;
    const KEY: &'static str = "kitchen";
    const NAME: &'static str = "Kitchen";
    const MACHINE_ORDER: bool = true;
    const LAYOUT_FIRST: bool = true;

    fn host(desk: &mut Desk) -> &mut Kitchen {
        &mut desk.kitchen
    }
}
