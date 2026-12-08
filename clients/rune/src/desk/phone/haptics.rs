//! What the phone's gestures play under the finger, through Rune's
//! haptics (`Tx::haptic`). A native host takes them after each frame
//! (`mobile::take_requests`) and plays them on prepared generators; a
//! shown macOS window plays them itself.

use rune::{Haptic, HapticOutcome, ImpactStrength, Tx};

use super::super::Desk;

/// What happened, which picks how it feels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Feedback {
    /// A hold was recognised: a selection or a program's drag began.
    Hold,
    /// Something was copied.
    Copied,
    /// A sideways drag crossed the point where lifting commits it.
    Detent,
    /// A sideways drag crossed the point where lifting steps over into
    /// another session: firmer than a tab's detent.
    Threshold,
    /// A value moved by one step: an arrow from the pad, a latch, a text
    /// size passed under a pinch.
    Step,
}

impl Feedback {
    /// The system haptic this plays as.
    pub(crate) const fn haptic(self) -> Haptic {
        match self {
            Self::Hold => Haptic::Impact(ImpactStrength::Medium),
            Self::Copied => Haptic::Notify(HapticOutcome::Success),
            Self::Detent => Haptic::Impact(ImpactStrength::Light),
            Self::Threshold => Haptic::Impact(ImpactStrength::Rigid),
            Self::Step => Haptic::Selection,
        }
    }

    /// Play this from outside a handler: Rune commits an update's haptics
    /// at once, and nothing in view changed.
    pub(super) fn play_now(self, rt: &mut rune::Runtime<Desk>) {
        rt.update_if(|_, tx| {
            tx.haptic(self.haptic());
            false
        });
    }
}

impl Desk {
    /// Play `feedback` with this frame, on the phone only. Rune keeps every
    /// request (a hold and a detent in one frame both play), coalescing a
    /// repeat of the same one within 30 ms.
    pub(in crate::desk) fn phone_feedback(&self, feedback: Feedback, tx: &mut Tx) {
        if self.phone.is_some() {
            tx.haptic(feedback.haptic());
        }
    }
}

/// The name a native host plays `haptic` by: its iOS feedback generator's
/// style or outcome, or `selection`.
pub(crate) const fn name(haptic: Haptic) -> &'static str {
    match haptic {
        Haptic::Selection => "selection",
        Haptic::Impact(ImpactStrength::Light) => "light",
        Haptic::Impact(ImpactStrength::Medium) => "medium",
        Haptic::Impact(ImpactStrength::Heavy) => "heavy",
        Haptic::Impact(ImpactStrength::Soft) => "soft",
        Haptic::Impact(ImpactStrength::Rigid) => "rigid",
        Haptic::Notify(HapticOutcome::Success) => "success",
        Haptic::Notify(HapticOutcome::Warning) => "warning",
        Haptic::Notify(HapticOutcome::Error) => "error",
    }
}

#[cfg(test)]
impl Feedback {
    /// The latest feedback played since Rune's haptics were last taken
    /// (taking them all), as a test reads it.
    pub(crate) fn taken(rt: &mut rune::Runtime<Desk>) -> Option<Self> {
        let last = rt.take_haptics().pop()?;
        let all = [
            Self::Hold,
            Self::Copied,
            Self::Detent,
            Self::Threshold,
            Self::Step,
        ];
        all.into_iter().find(|f| f.haptic() == last)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_feedback_plays_its_own_haptic_by_a_name_the_host_knows() {
        let all = [
            Feedback::Hold,
            Feedback::Copied,
            Feedback::Detent,
            Feedback::Threshold,
            Feedback::Step,
        ];
        let names: Vec<_> = all.iter().map(|f| name(f.haptic())).collect();
        assert_eq!(names, ["medium", "success", "light", "rigid", "selection"]);
    }
}
