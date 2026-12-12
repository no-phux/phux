//! Which foreground owner may yield the screen to a phone destination.

use super::super::Desk;
use crate::desk::input::Modal;

impl Desk {
    /// Whether a phone destination may take the screen now: nothing is
    /// foreground, or exactly the writable front's focused OpenCode prompt
    /// (whose draft and native input the after-frame lifecycle retires).
    /// Every other modal, including a dock or picker drawn by that feature,
    /// stays in charge.
    fn phone_navigation_admitted(&self) -> bool {
        match self.modal() {
            None => true,
            Some(Modal::FeatureField) => {
                crate::features::opencode::prompt_navigation_allowed(self)
            }
            Some(_) => false,
        }
    }

    /// Admit one phone destination. The admitted prompt's transient
    /// composition is cancelled here, before the page unmounts its field and
    /// the runtime would hand the marked text over as committed.
    pub(in crate::desk::phone) fn admit_phone_navigation(&mut self) -> bool {
        if !self.phone_navigation_admitted() {
            return false;
        }
        if matches!(self.modal(), Some(Modal::FeatureField)) {
            crate::features::opencode::cancel_prompt_composition(self);
        }
        true
    }
}
