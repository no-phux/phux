//! The hive view on the Desk: the fleet as bees. The scene is `crate::hive`;
//! the painter is `ui::hive`. The shared ways in and out are
//! `desk::scene_host`.

use super::Desk;
use super::scene_host::{FleetScene, SceneHost};
use super::surfaces::Playground;
use crate::hive;
use crate::playground::LayoutCache;

pub(crate) type Hive = SceneHost<hive::Hive>;

/// The meadow, hive box and comb by day and by night, painted once per
/// layout.
pub(crate) type Backdrop = LayoutCache<(rune::Shape, rune::Shape)>;

/// Machines as frames in a fixed order (a frame never moves when an agent
/// starts waiting); every agent the galaxy knows of as a bee.
impl FleetScene for hive::Hive {
    type Backdrop = Backdrop;
    const PLAYGROUND: Playground = Playground::Hive;
    const KEY: &'static str = "hive";
    const NAME: &'static str = "Hive";
    const MACHINE_ORDER: bool = true;
    const LAYOUT_FIRST: bool = true;

    fn host(desk: &mut Desk) -> &mut Hive {
        &mut desk.hive
    }
}
