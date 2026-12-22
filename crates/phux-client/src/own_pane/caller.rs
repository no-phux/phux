//! Who a process speaks as, and what it may do while that is in doubt.

use super::{Certainty, Doubt, OwnPane};
use crate::contract::{Refusal, codes};

/// Who this process speaks as in mail, claims and decisions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller {
    /// Its address ([`phux_work::caller_address`]).
    pub address: String,
    /// Why that may not be who it is.
    pub doubt: Option<Doubt>,
}

/// A call refused because of who made it, and the exit status that says so.
#[derive(Debug, Clone)]
pub struct Refused {
    /// What to report.
    pub refusal: Refusal,
    /// 2 for a caller that must name itself, 4 for one to retry.
    pub exit: u8,
}

impl Caller {
    /// `explicit`, the environment's address, or the pane. A pane that could
    /// not be checked is still the address, in doubt; one that was disproved
    /// is not, and leaves the person's name. `own_pane` runs only when
    /// nothing explicit decides.
    #[must_use]
    pub fn new(explicit: Option<&str>, own_pane: impl FnOnce() -> OwnPane) -> Self {
        let mut doubt = None;
        let address = phux_work::caller_address(explicit, || {
            let own = own_pane();
            doubt = own.doubt().cloned();
            match own {
                OwnPane::Confirmed(id) => Some(id),
                OwnPane::Doubted(doubt) if !doubt.disproved() => doubt.id,
                OwnPane::None | OwnPane::Doubted(_) => None,
            }
        });
        Self { address, doubt }
    }

    /// The doubt, for a caller that goes on all the same.
    #[must_use]
    pub fn note(&self) -> Option<String> {
        self.doubt
            .as_ref()
            .map(|doubt| format!("{doubt}; speaking as {}", self.address))
    }

    /// The caller of something that takes, changes or lasts under its name:
    /// its mail, a claim.
    ///
    /// # Errors
    ///
    /// The refusal when its pane could not be checked, to retry, and when it
    /// was shown not to be in it: the person's inbox is not a detached
    /// agent's, and a claim in the person's name misleads the others.
    pub fn checked(self) -> Result<Self, Refused> {
        let (code, exit, remedy) = match self.doubt.as_ref().map(|doubt| doubt.certainty) {
            None | Some(Certainty::Hidden) => return Ok(self),
            Some(Certainty::Unknown) => (codes::CALLER_UNKNOWN, 4, "retry, or say who you are"),
            Some(Certainty::Disproved) => (codes::USAGE_ERROR, 2, "say who you are"),
        };
        let doubt = self.doubt.map_or_default(|doubt| doubt.to_string());
        Err(Refused {
            refusal: Refusal::new(
                code,
                format!("{doubt}; nothing was read or changed"),
                format!(
                    "{remedy}: `--as ADDRESS` (MCP: `as`), or set {}. A background job of the \
                     agent in that pane passes `--as \"@$PHUX_TERMINAL_ID\"`",
                    phux_work::ADDRESS_ENV
                ),
            ),
            exit,
        })
    }
}
