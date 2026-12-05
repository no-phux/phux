//! The chrome's state vocabulary, in one place: which ladder state a
//! terminal's mark stands for, how that state draws (its tone, vector mark
//! and word), which marks are worth telling and the loudest of a group, and
//! the counts a heading shows. The sidebar, the tab strip, the identity
//! tile, the palette and the phone all draw state from here, so a change to
//! how a state looks lands once.

use phux_design::{State, Tone};
use rune::{Color, El, Icon, row};

use super::{Tokens, icons};
use crate::activity::Mark;
use crate::ui::tokens::{Type, Voice};

/// The ladder state a terminal's mark stands for. A shell's own
/// command counts as work under way; a bell asks for you, as the pane's
/// attention flag does.
pub(in crate::ui) const fn state_of(mark: Mark) -> State {
    match mark.state() {
        Some(state) => state,
        None => State::NeedsYou,
    }
}

/// Whether `mark` is worth a badge: attention, a result, or work under
/// way. A quiet or unknown terminal tells nothing.
pub(in crate::ui) fn tells(mark: Mark) -> bool {
    if mark == Mark::Bell {
        return true;
    }
    mark != Mark::None
        && matches!(
            state_of(mark),
            State::NeedsYou | State::Failed | State::Done | State::Working
        )
}

/// The loudest of a group's marks that is worth telling, by the ladder's
/// rank; `None` when none tells.
pub(in crate::ui) fn loudest(marks: impl IntoIterator<Item = Mark>) -> Option<Mark> {
    marks
        .into_iter()
        .filter(|m| tells(*m))
        .min_by_key(|m| state_of(*m).rank())
}

/// How a mark draws: its tone's ink, its vector mark and its word. A bell
/// keeps its own mark and tone.
pub(in crate::ui) struct Face {
    pub(in crate::ui) ink: Color,
    pub(in crate::ui) icon: &'static Icon,
    pub(in crate::ui) word: Option<&'static str>,
}

pub(in crate::ui) fn face(mark: Mark, t: &Tokens) -> Face {
    if mark == Mark::Bell {
        return Face {
            ink: t.status.tone(Tone::Bell).ink,
            icon: &icons::BELL,
            word: phux_design::word("bell"),
        };
    }
    let s = t.status.state(state_of(mark));
    Face {
        ink: s.tone.ink,
        icon: s.icon,
        word: s.word,
    }
}

/// What a screen reader names a row, a tab or an item: its title, then
/// the word for its state when it tells one (`review, needs you`), so the
/// state is heard where the badge is seen, never left to a description.
pub(in crate::ui) fn spoken(title: &str, mark: Mark, t: &Tokens) -> String {
    let word = tells(mark).then(|| face(mark, t).word).flatten();
    word.map_or_else(|| title.to_owned(), |word| format!("{title}, {word}"))
}

/// A mark's colour: its tone's, never a decoration.
pub(in crate::ui) fn mark_color(mark: Mark, ink: &Tokens) -> Color {
    face(mark, ink).ink
}

/// A small identity dot: a session's or machine's colour.
pub(in crate::ui) fn dot_size(t: &Tokens) -> f32 {
    t.space.s2 - t.space.s0_5
}

/// What a session's terminals ask of you, loudest first:
/// how many need you, failed and finished unseen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(in crate::ui) struct Counts {
    pub(in crate::ui) needs_you: usize,
    pub(in crate::ui) failed: usize,
    pub(in crate::ui) done: usize,
}

impl Counts {
    /// Only what needs you: a heading's attention count.
    const fn needing_you(needs_you: usize) -> Self {
        Self {
            needs_you,
            failed: 0,
            done: 0,
        }
    }

    pub(in crate::ui) const fn add(&mut self, mark: Mark) {
        match state_of(mark) {
            State::NeedsYou => self.needs_you += 1,
            State::Failed => self.failed += 1,
            State::Done => self.done += 1,
            _ => {}
        }
    }

    /// Everything here that asks for a person.
    pub(in crate::ui) const fn waiting(self) -> usize {
        self.needs_you + self.failed + self.done
    }

    /// Each rung with its count, loudest first.
    const fn rungs(self) -> [(State, usize); 3] {
        [
            (State::NeedsYou, self.needs_you),
            (State::Failed, self.failed),
            (State::Done, self.done),
        ]
    }
}

/// The plural a rung's count is spoken with (`2 need you`).
const fn plural_key(state: State) -> &'static str {
    match state {
        State::Failed => "count.failed",
        State::Done => "count.done",
        _ => "count.needs_you",
    }
}

/// One rung of a count: the state's mark and its number in the state's
/// tone, spoken as the plural. Every count of state in the chrome is this
/// one shape, at `ty`'s caption in medium tabular figures.
fn rung(state: State, n: usize, ty: &Type, t: &Tokens) -> El {
    let said = phux_design::plural(plural_key(state), u64::try_from(n).unwrap_or(u64::MAX))
        .unwrap_or_else(|| n.to_string());
    let look = t.status.state(state);
    row()
        .gap(t.space.s1)
        .items_center()
        .label(said)
        .child(
            rune::icon(look.icon, t.icon.size.xs)
                .color(look.tone.ink)
                .a11y_hidden(),
        )
        .child(
            rune::text(n.to_string())
                .font(ty.caption.medium().figures())
                .color(look.tone.ink)
                .a11y_hidden(),
        )
}

/// A quiet unboxed summary (`● 2  × 1  ✓ 3`), preserving tone, shape and
/// count. Rungs with nothing to count are left out.
fn histogram_in(counts: Counts, ty: &Type, t: &Tokens) -> El {
    row().gap(t.space.s1).items_center().children(
        (counts.rungs().into_iter())
            .filter(|(_, n)| *n > 0)
            .map(|(state, n)| rung(state, n, ty, t)),
    )
}

/// A folded session's one quiet cue: a dot in the loudest waiting state's
/// tone, spoken as the whole count (`2 need you, 1 failed`). `None` when
/// nothing inside asks for you.
pub(in crate::ui) fn attention_dot(counts: Counts, t: &Tokens) -> Option<El> {
    let (state, _) = counts.rungs().into_iter().find(|(_, n)| *n > 0)?;
    let said = (counts.rungs().into_iter())
        .filter(|(_, n)| *n > 0)
        .map(|(state, n)| {
            phux_design::plural(plural_key(state), u64::try_from(n).unwrap_or(u64::MAX))
                .unwrap_or_else(|| n.to_string())
        })
        .collect::<Vec<_>>()
        .join(", ");
    let size = dot_size(t);
    // Keyed by its state, the dot crossfades as the loudest state changes.
    let dot = rune::el()
        .key(format!("{state:?}"))
        .size(size, size)
        .radius(t.radius.full)
        .fill(t.status.state(state).tone.ink);
    let holder = rune::el()
        .key("session-attention-dot")
        .size(size, size)
        .label(said)
        .child(super::motion::status_mark(dot, state, t));
    // The dot comes and goes with its fold (a session folding over what
    // waits inside), so it fades; a change of state crossfades inside it.
    Some(holder.transition(super::motion::fade_on(t.motion.select, t)))
}

/// How many need you, as a heading counts them: the needs-you rung alone,
/// in `ty`, the type its heading is set in. The sidebar's headings, the
/// palette's Needs you section and the phone's headings all count
/// attention with this, so a phone's count differs only by its type.
pub(in crate::ui) fn attention_count(needs_you: usize, ty: &Type, t: &Tokens) -> El {
    histogram_in(Counts::needing_you(needs_you), ty, t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::Paint;

    #[test]
    fn only_a_state_worth_telling_gets_a_badge() {
        for mark in [
            Mark::Blocked,
            Mark::Failed,
            Mark::Done,
            Mark::Working,
            Mark::Bell,
        ] {
            assert!(tells(mark), "{mark:?}");
        }
        for mark in [Mark::None, Mark::Idle] {
            assert!(!tells(mark), "{mark:?}");
        }
        assert_eq!(
            loudest([Mark::Working, Mark::None, Mark::Blocked, Mark::Done]),
            Some(Mark::Blocked)
        );
        assert_eq!(loudest([Mark::None, Mark::Idle]), None);
    }

    #[test]
    fn a_mark_never_borrows_the_accent() {
        let ink = super::super::tokens_for(true, None);
        let t: &Tokens = ink.as_ref();
        for mark in [
            Mark::Blocked,
            Mark::Done,
            Mark::Failed,
            Mark::Bell,
            Mark::Working,
            Mark::Running,
            Mark::Background,
            Mark::Succeeded,
            Mark::Idle,
            Mark::None,
        ] {
            // Colour means state: a terminal's mark never borrows the accent.
            assert_ne!(face(mark, t).ink, t.roles.accent.accent.paint(), "{mark:?}");
        }
    }

    #[test]
    fn the_histogram_counts_only_what_asks_for_you() {
        let mut counts = Counts::default();
        for mark in [
            Mark::Blocked,
            Mark::Bell,
            Mark::Failed,
            Mark::Done,
            Mark::Done,
            Mark::Working,
            Mark::Idle,
        ] {
            counts.add(mark);
        }
        assert_eq!(
            counts,
            Counts {
                needs_you: 2,
                failed: 1,
                done: 2
            }
        );
        assert_eq!(counts.waiting(), 5);
    }
}
