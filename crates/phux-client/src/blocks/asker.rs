//! [`Asker`]: who `self` is.

use phux_protocol::v2::words::Phrase;
use phux_protocol::v2::{Attribution, BlockRef, Evidence, Open, Party, PrincipalId};

/// Who the server knows this caller to be: `HELLO_OK.you`, or
/// `CALLER_ATTACHED.you` on a connection that speaks for several.
///
/// Never made from a variable or a parent process: a program that was only
/// started from a block inherits both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asker {
    /// This block.
    Block {
        /// It.
        block: BlockRef,
        /// Whether what it says counts as said by the agent there. A command
        /// typed in a shell can place and open, and can't sign.
        signs: bool,
    },
    /// Someone the server knows, who is in no block: a person at an app, an
    /// automation key.
    NoBlock {
        /// What they are called, if anything.
        name: Option<String>,
        /// The credential they came with. The owner has none here.
        credential: Option<String>,
    },
    /// Nobody the server can confirm.
    Unconfirmed,
}

/// Words that depend on who is asking, from someone for whom they mean
/// nothing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AskerError {
    /// Nobody confirmed the caller.
    #[error(
        "`{0}` depends on the block you run in, and phux can't confirm which that is; name a \
         block, such as `@7`"
    )]
    Unconfirmed(Phrase),
    /// The caller is known, and no block it runs in is.
    #[error("`{said}` depends on the block you run in, and phux knows of none that {} runs in; name a block, such as `@7`",
        .name.as_deref().unwrap_or("this client"))]
    NoBlock {
        /// What was said.
        said: Phrase,
        /// Who said it.
        name: Option<String>,
    },
}

impl AskerError {
    /// A stable word for a program.
    #[must_use]
    pub const fn reason(&self) -> &'static str {
        match self {
            Self::Unconfirmed(_) => "caller_unconfirmed",
            Self::NoBlock { .. } => "caller_has_no_block",
        }
    }
}

impl Asker {
    /// Who the server says it is.
    #[must_use]
    pub fn new(you: Option<&Attribution>) -> Self {
        let Some(you) = you else {
            return Self::Unconfirmed;
        };
        let signs = match &you.evidence {
            Open::Known(Evidence::Issued | Evidence::Vouched { .. }) => true,
            Open::Known(Evidence::SameSession) => false,
            // Heard from someone, or in a way this build does not know.
            _ => return Self::Unconfirmed,
        };
        match &you.party {
            Open::Known(Party::Block(block)) => Self::Block {
                block: *block,
                signs,
            },
            Open::Known(Party::Principal(principal)) => Self::NoBlock {
                name: you.label.clone(),
                credential: match principal {
                    Open::Known(PrincipalId::Credential(id)) => Some(id.clone()),
                    _ => None,
                },
            },
            Open::Known(Party::Outside { .. }) => Self::NoBlock {
                name: you.label.clone(),
                credential: None,
            },
            _ => Self::Unconfirmed,
        }
    }

    /// Refuse words that mean nothing from this caller. Call it for every
    /// phrase before sending anything.
    ///
    /// # Errors
    ///
    /// [`AskerError`] for `self`, `starter`, or a side of the caller, from
    /// one without a confirmed block.
    pub fn check(&self, said: &Phrase) -> Result<(), AskerError> {
        if !said.is_about_the_asker() {
            return Ok(());
        }
        match self {
            Self::Block { .. } => Ok(()),
            Self::Unconfirmed => Err(AskerError::Unconfirmed(said.clone())),
            Self::NoBlock { name, .. } => Err(AskerError::NoBlock {
                said: said.clone(),
                name: name.clone(),
            }),
        }
    }
}
