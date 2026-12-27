//! The visible bell: a program that rings in the pane you are looking at
//! flashes that pane's edge for a moment. A bell out of sight is the inbox's, counted as any status is.

use phux_protocol::ids::ResourceId;

/// How long the edge stays lit, in seconds.
pub(crate) const FLASH_SECS: f64 = 0.3;

#[derive(Debug, Default)]
pub(crate) struct Bell {
    /// The pane lit and when its flash ends, on the window's clock.
    lit: Option<(ResourceId, f64)>,
}

impl Bell {
    /// `pane` rang where you can see it at `now`: light its edge.
    pub(crate) fn ring(&mut self, pane: &ResourceId, now: f64) {
        self.lit = Some((pane.clone(), now + FLASH_SECS));
    }

    #[cfg(test)]
    pub(crate) fn lit(&self, pane: &ResourceId) -> bool {
        self.lit.as_ref().is_some_and(|(lit, _)| lit == pane)
    }

    /// Put the edge out once its time is up; true when it went.
    pub(crate) fn settle(&mut self, now: f64) -> bool {
        let done = self.lit.as_ref().is_some_and(|(_, until)| now >= *until);
        if done {
            self.lit = None;
        }
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ring_lights_its_pane_alone_until_its_time_is_up() {
        let mut bell = Bell::default();
        let (one, two) = (ResourceId::local(1), ResourceId::local(2));
        bell.ring(&one, 10.0);
        assert!(bell.lit(&one));
        assert!(!bell.lit(&two));
        assert!(!bell.settle(10.1));
        assert!(bell.settle(10.0 + FLASH_SECS));
        assert!(!bell.lit(&one));
        assert!(!bell.settle(20.0));
    }
}
