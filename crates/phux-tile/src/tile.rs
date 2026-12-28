//! What a tile hears and says.

use std::path::PathBuf;

use phux_core::block::{BlockKey, Opaque, Outcome, RunId};
use phux_resource::creator::{
    Call, CallFailed, Input, NewSnapshot, Report, Size, Start, StartFailed, Stop, Tag,
};
use serde_json::Value;
use tokio::sync::mpsc;

/// Which tile: its block and its run.
pub type Key = (BlockKey, RunId);

/// What a program makes.
pub trait Kind {
    /// The folder that is this program's alone, beside the server's socket: it
    /// is `phux.pages` for `pages` and `phux.sock`.
    const FOLDER: &'static str;

    /// The declaration, as the server reads it.
    fn declaration(&self) -> Value;

    /// What a person should know before one with these options begins, in one
    /// line.
    fn note(&self, options: &Opaque) -> Option<String>;

    /// The same with nothing left out, if the note leaves something out: that
    /// is read by everyone in the session, and this by who may do everything.
    fn whole(&self, options: &Opaque) -> Option<String>;

    /// Begin a tile, on this thread and without waiting. It says
    /// [`Said::Started`] once and [`Said::Over`] last, and has removed `home`
    /// by then, which is its own and is not there yet.
    fn begin(
        &self,
        start: Start,
        home: PathBuf,
        voice: Voice,
        told: mpsc::UnboundedReceiver<Order>,
    );
}

/// What a tile is told.
#[derive(Debug)]
pub enum Order {
    /// What a person did in it.
    Input(Input),
    /// How large it is seen.
    Size(Size),
    /// Whether anybody looks at this output.
    Watched(Tag, bool),
    /// A method, to be answered with the same number.
    Call(u64, Box<Call>),
    /// The server has the picture that was given it last.
    Taken(Tag),
    /// The server came back, and knows nothing of what was shown.
    Again,
    /// It is to end.
    Stop(Stop),
}

/// What a tile says.
#[derive(Debug)]
pub enum Said {
    /// It runs, or cannot.
    Started(Result<(), StartFailed>),
    /// What the server is told of it.
    Report(Report),
    /// A picture. The next one of that output waits for [`Order::Taken`].
    Picture(Tag, NewSnapshot),
    /// It lives and dies with that block from now on.
    With(BlockKey),
    /// The answer to [`Order::Call`].
    Answer(u64, Result<Opaque, CallFailed>),
    /// It ended.
    Over(Outcome),
}

/// Where a tile says it, under its name.
#[derive(Debug, Clone)]
pub struct Voice {
    pub(crate) key: Key,
    pub(crate) to: mpsc::UnboundedSender<(Key, Said)>,
}

impl Voice {
    /// Say it.
    pub fn say(&self, said: Said) {
        // Nobody hears it when this program ends.
        let _ = self.to.send((self.key, said));
    }
}

/// It could not begin: what of it failed, and why.
#[must_use]
pub fn failed_at(stage: &str, why: String) -> Said {
    Said::Started(Err(StartFailed {
        stage: stage.to_owned(),
        errno: None,
        why,
    }))
}
