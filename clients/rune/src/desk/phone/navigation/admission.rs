//! Which foreground owner may yield the screen to a phone destination.

use super::super::Desk;
use crate::desk::input::Modal;

impl Desk {
    /// Admit one phone destination. The admitted prompt's transient
    /// composition is cancelled here, before the page unmounts its field and
    /// the runtime would hand the marked text over as committed. Every higher
    /// owner stays in charge; the owning feature decides which field may yield.
    pub(in crate::desk::phone) fn admit_phone_navigation(&mut self) -> bool {
        match self.modal() {
            None => true,
            Some(Modal::FeatureField) => crate::features::admit_phone_navigation(self),
            Some(_) => false,
        }
    }
}
