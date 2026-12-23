//! How long nothing must arrive before the start of a sequence is a key.
use std::time::Duration;

/// A terminal on this machine writes a sequence at once, and whoever uses a
/// modal editor pays this for every Escape.
const HERE: Duration = Duration::from_millis(10);
/// A link can deliver a sequence in two parts. Neovim waits as long.
const OVER_A_LINK: Duration = Duration::from_millis(50);
/// After `ESC O`, `ESC [` and the like. Only an Alt chord waits for it.
const OPENER: Duration = Duration::from_millis(100);

/// What is known of the outer terminal that decides the wait.
#[derive(Debug, Default)]
pub(super) struct Silence {
    link: bool,
    asked: bool,
    /// The terminal said that it disambiguates: an Escape and an Alt chord
    /// have sequences of their own, so an ESC always begins one.
    named: bool,
}

impl Silence {
    pub(super) const fn new() -> Self {
        Self {
            link: false,
            asked: false,
            named: false,
        }
    }

    pub(super) const fn set_link(&mut self, link: bool) {
        self.link = link;
    }

    /// The answer to `CSI ? u` is for this client. Without it, one may be for
    /// a program that has the terminal to itself and changes the flags later.
    pub(super) const fn set_asked(&mut self) {
        self.asked = true;
    }

    /// Reads the parameters of `CSI ? flags u`, the answer about the kitty
    /// keyboard. Answers whether it was one.
    pub(super) fn hear(&mut self, params: &[u8]) -> bool {
        let Some(flags) = params.strip_prefix(b"?") else {
            return false;
        };
        self.named = self.asked
            && flags
                .last()
                .is_some_and(|b| b.is_ascii_digit() && b & 1 == 1);
        true
    }

    /// The wait when `opener` came last, or `None` when no silence settles it.
    pub(super) const fn after(&self, opener: u8) -> Option<Duration> {
        if self.named {
            return None;
        }
        Some(match opener {
            0x1B if self.link => OVER_A_LINK,
            0x1B => HERE,
            _ => OPENER,
        })
    }
}
