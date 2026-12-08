//! The visible bell: a program that rings in the pane you are looking at
//! flashes that pane's edge for a moment and plays `[rune.activity.bell]`'s
//! `sound`. A bell out of sight is the inbox's, counted as any status is.

use phux_protocol::ids::ResourceId;

use super::{Policy, Status};

/// How long the edge stays lit, in seconds.
pub(crate) const FLASH_SECS: f64 = 0.3;

#[derive(Debug, Default)]
pub(crate) struct Bell {
    /// The pane lit and when its flash ends, on the window's clock.
    lit: Option<(ResourceId, f64)>,
}

impl Bell {
    /// `pane` rang where you can see it at `now`: light its edge and play
    /// the bell's sound.
    pub(crate) fn ring(&mut self, pane: &ResourceId, now: f64, policy: &Policy) {
        self.lit = Some((pane.clone(), now + FLASH_SECS));
        crate::dock::play(&policy.of(Status::Bell).sound);
    }

    /// Put the edge out once its time is up; true when it went.
    pub(crate) fn settle(&mut self, now: f64) -> bool {
        let done = self.lit.as_ref().is_some_and(|(_, until)| now >= *until);
        if done {
            self.lit = None;
        }
        done
    }

    /// Whether `pane`'s edge is lit.
    pub(crate) fn lit(&self, pane: &ResourceId) -> bool {
        self.lit.as_ref().is_some_and(|(lit, _)| lit == pane)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ring_lights_its_pane_alone_until_its_time_is_up() {
        let _ = crate::dock::record::take();
        let mut bell = Bell::default();
        let config = phux_config_core::loader::parse_client(
            "[rune.activity.bell]\nsound = true\n",
            std::path::Path::new("c.toml"),
        )
        .expect("parses");
        let policy = Policy::new(&config.rune.activity, config.notifications);
        let (one, two) = (ResourceId::local(1), ResourceId::local(2));
        bell.ring(&one, 10.0, &policy);
        assert!(bell.lit(&one));
        assert!(!bell.lit(&two));
        assert!(!bell.settle(10.1));
        assert!(bell.settle(10.0 + FLASH_SECS));
        assert!(!bell.lit(&one));
        assert!(!bell.settle(20.0));
        assert_eq!(
            crate::dock::record::take().played,
            vec![crate::alerts::Sound::Alert]
        );
        // Silent by default.
        bell.ring(&one, 30.0, &Policy::default());
        assert!(crate::dock::record::take().played.is_empty());
    }
}
