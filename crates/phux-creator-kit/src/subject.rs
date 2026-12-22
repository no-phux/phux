//! How a creator describes itself to the checks.

use phux_core::block::{Attribution, CreatorName, ExternalId, FlavorName, Opaque};
use phux_resource::creator::{Body, Local, Reply, Size, Tag};

use crate::link::Link;

/// A creator to check. Each check makes a new one.
pub trait Subject {
    /// The name it is installed under.
    fn creator(&self) -> CreatorName;

    /// Which form of the contract it speaks.
    fn form(&self) -> Form;

    /// Connect it and return core's end. Called again after the last
    /// connection was cut: the same creator, with whatever it still holds.
    fn connect(&self) -> Link;

    /// The server is about to replace itself. A program of its own hears
    /// nothing of it.
    fn hand_over(&self) -> Local<()> {
        Box::pin(std::future::ready(()))
    }

    /// Something happens on its own side, without anyone in phux asking.
    /// Says whether it did.
    fn stir(&self) -> bool {
        false
    }

    /// How many runs it really started, if it counts.
    fn began(&self) -> Option<usize> {
        None
    }

    /// Whether it would connect again by itself now. `None` when nobody can
    /// tell from here. A linked creator never connects.
    fn redials(&self) -> Option<bool> {
        None
    }

    /// Something it announced stops being shared with phux, connected or
    /// not. Says its own id and the name phux knew it by.
    fn go_private(&self) -> Option<(ExternalId, String)> {
        None
    }

    /// What to try on it.
    fn samples(&self) -> Samples;
}

/// Which form of the contract a creator speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    /// Linked into the server. It gets no credit: core reads as it writes.
    Linked,
    /// A program of its own.
    Outside,
}

/// Examples only the creator's author can give. A check that needs one that
/// is missing is skipped and says so.
#[derive(Debug, Clone, Default)]
pub struct Samples {
    /// Something to open. Without it the checks use what the creator
    /// announces.
    pub opens: Option<Opens>,
    /// Whether it has things of its own that it announces.
    pub announces: bool,
    /// Whether it still holds its runs after the connection was cut.
    pub comes_back: bool,
    /// Methods that change nothing.
    pub reads: Vec<MethodSample>,
    /// A method that changes something, is declared [`Once`], and leaves a
    /// record in the log `called_log`.
    ///
    /// [`Once`]: phux_resource::creator::Repeat::Once
    pub calls: Option<MethodSample>,
    /// The log `calls` leaves a record in.
    pub called_log: Option<Tag>,
    /// Input, and what it shows for it.
    pub input: Option<InputSample>,
    /// A size it can be.
    pub size: Option<Size>,
    /// A call that makes it ask something, and an answer that fits.
    pub asks: Option<(MethodSample, Reply)>,
    /// Someone it must refuse on its own side, though core let them through.
    pub stranger: Option<Attribution>,
}

/// Whom a method is asked of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum On {
    /// One block.
    Block,
    /// The creator itself.
    Creator,
}

/// Something to open.
#[derive(Debug, Clone)]
pub struct Opens {
    /// The flavor.
    pub flavor: FlavorName,
    /// Options it can start.
    pub good: Opaque,
    /// Options it can't.
    pub bad: Opaque,
}

/// A method to use.
#[derive(Debug, Clone)]
pub struct MethodSample {
    /// Its name.
    pub method: Tag,
    /// What it is asked of.
    pub on: On,
    /// Arguments it takes.
    pub args: Opaque,
}

/// Input and what comes of it.
#[derive(Debug, Clone)]
pub struct InputSample {
    /// The format.
    pub format: Tag,
    /// Each piece, in order.
    pub pieces: Vec<Body>,
    /// The stream it shows in.
    pub output: Tag,
    /// What the stream then holds, somewhere in it.
    pub shows: Vec<u8>,
}
