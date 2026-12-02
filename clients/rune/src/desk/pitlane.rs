//! The pit lane view on the Desk: the fleet as race cars. The scene is
//! `crate::pitlane`; the painter is `ui::pitlane`. The shared ways in and
//! out are `desk::scene_host`.

use super::Desk;
use super::scene_host::{FleetScene, SceneHost};
use super::surfaces::Playground;
use crate::pitlane;
use crate::playground::LayoutCache;

pub(crate) type PitLane = SceneHost<pitlane::PitLane>;

/// The grounds by day and by night, drawn once per layout.
pub(crate) type Backdrop = LayoutCache<(rune::Shape, rune::Shape)>;

/// Machines as garages in the galaxy's order, every agent it knows of as a car.
impl FleetScene for pitlane::PitLane {
    type Backdrop = Backdrop;
    const PLAYGROUND: Playground = Playground::PitLane;
    const KEY: &'static str = "pitlane";
    const NAME: &'static str = "Pit Lane";
    const MACHINE_ORDER: bool = false;
    const LAYOUT_FIRST: bool = false;

    fn host(desk: &mut Desk) -> &mut PitLane {
        &mut desk.pitlane
    }
}
