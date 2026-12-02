//! The reef view on the Desk: the fleet as fish, schooled as the galaxy
//! relates them. The scene is `crate::reef`; the painter is `ui::reef`. The
//! shared ways in and out are `desk::scene_host`.

use super::Desk;
use super::fleet::{Agent, Machine};
use super::scene_host::{FleetScene, FromFleet, SceneHost, who};
use super::surfaces::Playground;
use crate::galaxy::{self, Kin};
use crate::playground::LayoutCache;
use crate::reef::{self, Swimmer};

pub(crate) type Reef = SceneHost<reef::Reef>;

#[derive(Debug, Default)]
pub struct Backdrop {
    /// The caustic tile the sand's light is drawn with, made once.
    pub caustic: rune::Pixels,
    /// The water and the sand by day and by night, once per layout.
    pub still: LayoutCache<[rune::Shape; 4]>,
}

/// Machines as reefs in the galaxy's order, every agent it knows of as a fish.
impl FleetScene for reef::Reef {
    type Backdrop = Backdrop;
    const PLAYGROUND: Playground = Playground::Reef;
    const KEY: &'static str = "reef";
    const NAME: &'static str = "Reef";
    const MACHINE_ORDER: bool = false;
    const LAYOUT_FIRST: bool = false;

    fn host(desk: &mut Desk) -> &mut Reef {
        &mut desk.reef
    }

    fn on_toggle(backdrop: &mut Backdrop) {
        if backdrop.caustic.size() == (0, 0) {
            (backdrop.caustic).set(reef::TILE, reef::TILE, reef::caustic_tile());
        }
    }
}

/// Schools are the galaxy's related agents on one machine.
impl FromFleet for Swimmer {
    fn from_fleet(planets: &[Machine]) -> Vec<Self> {
        let stars: Vec<(usize, &Agent)> = planets
            .iter()
            .enumerate()
            .flat_map(|(at, p)| p.agents.iter().map(move |s| (at, s)))
            .collect();
        let kin: Vec<Kin<'_>> = stars
            .iter()
            .map(|(at, s)| Kin {
                host: &planets[*at].name,
                session: &s.session,
                project: s.project.as_deref(),
            })
            .collect();
        // A school swims in one reef: related agents on two machines are
        // linked in the galaxy, not herded into one machine's water.
        let pairs: Vec<(usize, usize)> = galaxy::related(&kin)
            .into_iter()
            .filter(|&(a, b)| stars[a].0 == stars[b].0)
            .collect();
        let schools = schools(stars.len(), &pairs);
        // A school's lane is keyed like the prototype's, host/project, from
        // its first agent (its session when it has no project).
        let lanes: Vec<f32> = stars
            .iter()
            .map(|(at, s)| {
                let what = s.project.as_deref().unwrap_or(&s.session);
                reef::lane(&format!("{}/{what}", planets[*at].name))
            })
            .collect();
        stars
            .iter()
            .zip(schools)
            .map(|(&(at, s), school)| Self {
                who: who(at, s),
                school,
                lane: lanes[school],
            })
            .collect()
    }
}

/// A school per connected group of `pairs` over `n` agents.
fn schools(n: usize, pairs: &[(usize, usize)]) -> Vec<usize> {
    const fn find(root: &mut [usize], i: usize) -> usize {
        let mut i = i;
        while root[i] != i {
            root[i] = root[root[i]];
            i = root[i];
        }
        i
    }
    let mut root: Vec<usize> = (0..n).collect();
    for &(a, b) in pairs {
        let (ra, rb) = (find(&mut root, a), find(&mut root, b));
        root[ra.max(rb)] = ra.min(rb);
    }
    (0..n).map(|i| find(&mut root, i)).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn related_agents_share_a_school() {
        assert_eq!(super::schools(5, &[(0, 1), (1, 3)]), vec![0, 0, 2, 0, 4]);
        assert_eq!(super::schools(3, &[(1, 2), (0, 2)]), vec![0, 0, 0]);
    }
}
