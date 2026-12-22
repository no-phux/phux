//! Who a process speaks as, and what it may do while that is in doubt.

use super::{Doubt, OwnPane};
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
                OwnPane::Doubted(doubt) if !doubt.disproved => doubt.id,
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

    /// The caller of something that lasts under its name, such as a claim.
    ///
    /// # Errors
    ///
    /// The refusal, to retry, when its pane could not be checked.
    pub fn checked(self) -> Result<Self, Refused> {
        match &self.doubt {
            Some(doubt) if !doubt.disproved => Err(Refused {
                refusal: Refusal::new(
                    codes::CALLER_UNKNOWN,
                    format!("{doubt}; nothing was changed"),
                    "retry, or say who you are: `--as ADDRESS` (MCP: `as`), or set \
                     PHUX_AGENT_ADDRESS",
                ),
                exit: 4,
            }),
            _ => Ok(self),
        }
    }

    /// The owner of the inbox a call reads or changes.
    ///
    /// # Errors
    ///
    /// As [`Self::checked`], and when the caller was shown not to be in its
    /// pane: the person's inbox is not a detached agent's.
    pub fn with_inbox(self) -> Result<Self, Refused> {
        let caller = self.checked()?;
        let Some(doubt) = &caller.doubt else {
            return Ok(caller);
        };
        Err(Refused {
            refusal: Refusal::new(
                codes::USAGE_ERROR,
                format!("{doubt}; no mail was read or changed"),
                "say whose mail it is: `--as ADDRESS` (MCP: `as`), or set PHUX_AGENT_ADDRESS",
            ),
            exit: 2,
        })
    }
}
