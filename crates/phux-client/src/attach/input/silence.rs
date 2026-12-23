//! How long nothing must arrive before the start of a sequence is a key.
use std::time::Duration;

use phux_protocol::input::InputEvent;
use phux_protocol::input::key::{ModSet, PhysicalKey};

use super::key::{alt_key, make_named_key};
use super::{State, StdinParser};

/// A terminal on this machine writes a sequence at once, and whoever uses a
/// modal editor pays this for every Escape.
const HERE: Duration = Duration::from_millis(10);
/// A link can deliver a sequence in two parts. Neovim waits as long.
const OVER_A_LINK: Duration = Duration::from_millis(50);
/// Where no key of the terminal's own waits for it: after `ESC O`, `ESC [` and
/// the like, which only an Alt chord can be, and after any ESC of a terminal
/// that disambiguates. A script or a key map may still send it a plain Escape.
const RARELY: Duration = Duration::from_millis(100);

/// What is known of the outer terminal that decides the wait.
#[derive(Debug, Default)]
pub(super) struct Silence {
    link: bool,
    asked: bool,
    /// The terminal said that it disambiguates: an Escape and an Alt chord
    /// have sequences of their own, so the ESC of a key always begins one.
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

    /// The wait when `opener` came last.
    pub(super) const fn after(&self, opener: u8) -> Duration {
        match opener {
            0x1B if self.named => RARELY,
            0x1B if self.link => OVER_A_LINK,
            0x1B => HERE,
            _ => RARELY,
        }
    }
}

impl StdinParser {
    /// The last byte of the sequence in progress, if it could be a key instead:
    /// ESC for a lone one, `O` for `ESC O`.
    const fn opened_by(&self) -> Option<u8> {
        match self.state {
            State::Escape => Some(0x1B),
            State::Csi if self.buf.is_empty() => Some(b'['),
            State::Ss3 => Some(b'O'),
            State::StringStart { opener } => Some(opener),
            _ => None,
        }
    }

    /// How long to wait before a [`flush`](Self::flush), when what was typed
    /// last is a key or the start of a sequence and only silence tells which.
    /// Other partial sequences never flush, so arming the idle timer for them
    /// would only wake the loop for nothing.
    #[must_use]
    pub fn flush_after(&self) -> Option<Duration> {
        Some(self.silence.after(self.opened_by()?))
    }

    /// Once stdin has gone idle, emit a pending lone ESC as the Escape key and
    /// a pending `ESC O` as Alt+Shift+O; `ESC P` and the like the same.
    /// Every other in-progress sequence is kept for the next read.
    pub fn flush(&mut self) -> Vec<InputEvent> {
        let mut out = Vec::new();
        self.flush_into(&mut out);
        out
    }

    /// [`flush`](Self::flush), appending into a caller-owned buffer.
    pub fn flush_into(&mut self, out: &mut Vec<InputEvent>) {
        let Some(opener) = self.opened_by() else {
            return;
        };
        self.state = State::Ground;
        out.extend(
            match opener {
                0x1B => Some(make_named_key(PhysicalKey::Escape, ModSet::empty())),
                b => alt_key(b),
            }
            .map(InputEvent::Key),
        );
    }
}

/// Whether `b` can come first in a string that a terminal sends after `opener`,
/// or ends an empty one. What is missing here is typed into the pane, so it
/// has every answer known, also to what only a program in a pane asks:
///
/// - `ESC P` (DCS): `0$r` `1$r` settings (DECRQSS), `0+r` `1+r` termcap
///   (XTGETTCAP), `1$u` `2$u` cursor and tabs (DECRQPSR), `1$s` state
///   (DECRQTSR), `0!u` `1!u` character set (DECRQUPSS), `n!~` checksum
///   (DECRQCRA); `>|` name and version (XTVERSION); `!|` unit id (DA3);
///   `@kitty-cmd` kitty's remote control. `$` and `+` are for a terminal that
///   leaves the number out.
/// - `ESC ]` (OSC): a number, as in 4, 10 to 19 and 21 colours, 52 and 5522
///   clipboard, 99 notifications, 1337 iTerm2; `L` and `l` icon and window
///   title (XTWINOPS 20 and 21).
/// - `ESC _` (APC): `G` kitty graphics, `25a1` glyphs.
/// - `ESC X` (SOS) and `ESC ^` (PM): no terminal sends them.
///
/// phux itself asks for OSC 10 and 11, and passes on a pane's OSC 52.
///
/// A digit right after Alt+Shift+P can be either. It is taken for an answer:
/// that loses the keys up to the next Escape, where the other mistake would
/// type a terminal's answer into a shell.
pub(super) const fn begins_answer(opener: u8, b: u8) -> bool {
    match (opener, b) {
        (_, 0x07 | 0x1B) | (b'P' | b']' | b'_', b'0'..=b'9') => true,
        (b'P', _) => matches!(b, b'>' | b'!' | b'@' | b'$' | b'+'),
        (b']', _) => matches!(b, b'L' | b'l'),
        (b'_', _) => b == b'G',
        _ => false,
    }
}
