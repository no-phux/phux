//! The pitch view on the Desk: the fleet as players, and the background
//! painted on a worker. The scene is `crate::pitch`; the painter is
//! `ui::pitch`. The shared ways in and out are `desk::scene_host`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use super::Desk;
use super::scene_host::{FleetScene, SceneHost};
use super::surfaces::Playground;
use crate::pitch::{self, ground};

pub(crate) type Pitch = SceneHost<pitch::Pitch>;

#[derive(Debug, Default)]
pub struct Backdrop {
    /// The background by day and by night, and the layout each was painted for.
    pub ground: [rune::Pixels; 2],
    /// A cloud's shadow, made once.
    pub cloud: rune::Pixels,
    painted: [u64; 2],
    /// A background is being painted on a worker; the newest layout asked for.
    painting: Arc<AtomicBool>,
    newest: Arc<AtomicU64>,
}

impl Backdrop {
    /// Paint the day or night background the scene shows, once per layout,
    /// on a worker: a night one takes most of 100 ms, and a window being
    /// resized shows the last one stretched meanwhile. One at a time; a
    /// layout overtaken while it paints is dropped.
    fn paint_ground(&mut self, scene: &pitch::Pitch) {
        let (nt, laid) = (scene.stage.nt, scene.stage.generation);
        self.newest.store(laid, Ordering::Relaxed);
        for (i, shown) in [nt < 0.99, nt > 0.01].into_iter().enumerate() {
            if !shown || self.painted[i] == laid || self.painting.swap(true, Ordering::AcqRel) {
                continue;
            }
            self.painted[i] = laid;
            let (scene, pixels) = (scene.clone(), self.ground[i].clone());
            let (painting, newest) = (self.painting.clone(), self.newest.clone());
            std::thread::spawn(move || {
                let image = ground::render(&scene, i == 1);
                if let Some((w, h, rgba)) = image.filter(|_| newest.load(Ordering::Relaxed) == laid)
                {
                    pixels.set(w, h, rgba);
                }
                painting.store(false, Ordering::Release);
            });
        }
    }
}

/// Machines as squads in a fixed order, every agent the galaxy knows of as
/// a player.
impl FleetScene for pitch::Pitch {
    type Backdrop = Backdrop;
    const PLAYGROUND: Playground = Playground::Pitch;
    const KEY: &'static str = "pitch";
    const NAME: &'static str = "Pitch";
    const MACHINE_ORDER: bool = true;
    const LAYOUT_FIRST: bool = false;

    fn host(desk: &mut Desk) -> &mut Pitch {
        &mut desk.pitch
    }

    fn on_toggle(backdrop: &mut Backdrop) {
        if backdrop.cloud.size() == (0, 0) {
            backdrop
                .cloud
                .set(ground::GLOW, ground::GLOW, ground::glow_tile());
        }
    }

    fn after_advance(&self, backdrop: &mut Backdrop) {
        backdrop.paint_ground(self);
    }
}
