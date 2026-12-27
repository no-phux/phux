//! What a program that ended leaves to look at. It stays as long as its block
//! does, also when the server is replaced.

use std::sync::{Arc, Mutex};

use phux_core::block::Opaque;
use phux_core::screen::ScreenState;
use phux_protocol::v2::host::TEXT;
use phux_protocol::v2::terminal::{GET_SCREEN, USUAL_HISTORY, read_older};
use phux_resource::creator::{
    Answer, AnswerVerdict, BlockIo, Call, CallFailed, Carried, Cut, Gone, Hold, Input,
    InputVerdict, Local, OpenView, Refused, Size, Started, Stop, ViewFailed, ViewStart,
};
use phux_terminal_api::actor::TerminalHandle;
use serde::{Deserialize, Serialize};

use super::picture::{MOST_HISTORY, PICTURE_BYTES, draw};
use super::text::Kept;
use super::{VT, lock, named, ready, screen};

/// How it goes to the next server process: JSON.
pub(super) const FORMAT: &str = "terminal.left/1";

/// See the [module](self).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Left {
    pub(super) usual: Cut,
    /// With all the history that fits, when the usual one leaves some out.
    #[serde(default)]
    pub(super) whole: Option<Cut>,
    /// The same as text.
    #[serde(default)]
    text: Kept,
    /// What stood on the screen. Absent when it could not be read, or was kept
    /// by a build that did not.
    #[serde(default)]
    pub(super) screen: Option<ScreenState>,
}

/// What a program shows now, or what it left if it goes meanwhile. That is there
/// before its terminal is gone, and a drawing cut short may lack its history.
pub(super) async fn draw_or_left(
    terminal: &TerminalHandle,
    last: &Mutex<Option<Arc<Left>>>,
    lines: u32,
) -> Option<Cut> {
    let drawn = draw(terminal, lines).await;
    let left = lock(last).as_ref().map(|left| left.with(lines));
    left.or(drawn)
}

impl Left {
    pub(super) async fn of(terminal: &TerminalHandle) -> Option<Arc<Self>> {
        let usual = draw(terminal, USUAL_HISTORY).await?;
        let whole = if usual.leaves_out {
            draw(terminal, 0).await
        } else {
            None
        };
        let text = Kept::of(terminal, MOST_HISTORY, PICTURE_BYTES).await;
        let screen = screen::last(terminal).await;
        Some(Arc::new(Self {
            usual,
            whole,
            text,
            screen,
        }))
    }

    /// The one that has so many lines of history, 0 for all.
    fn with(&self, lines: u32) -> Cut {
        let is_usual = (1..=USUAL_HISTORY).contains(&lines);
        let whole = self.whole.as_ref().filter(|_| !is_usual);
        whole.unwrap_or(&self.usual).clone()
    }

    /// Take back what [`BlockIo::carry`] gave in the process before.
    pub(super) fn read(state: &Opaque) -> Result<Started, String> {
        let left: Self = serde_json::from_slice(&state.bytes).map_err(|why| why.to_string())?;
        Ok(Started {
            io: Arc::new(left),
            fast: None,
            proc: None,
        })
    }
}

fn gone() -> Refused {
    Refused::new("its program is gone")
}

impl BlockIo for Left {
    fn input(&self, _: Input) -> Option<InputVerdict> {
        Some(InputVerdict::NotTaken)
    }

    fn resize(&self, _: Size) -> Result<(), Refused> {
        Err(gone())
    }

    fn call(&self, call: Call) -> Local<Result<Opaque, CallFailed>> {
        let screen = self.screen.as_ref();
        ready(match (call.method.as_str(), screen) {
            (TEXT, _) => self.text.answer(&call),
            (GET_SCREEN, Some(screen)) => screen::answer_from(screen, &call),
            _ => Err(gone().into()),
        })
    }

    fn answer(&self, _: Answer) -> Local<AnswerVerdict> {
        ready(AnswerVerdict::TooLate)
    }

    fn carry(&self) -> Local<Result<Option<Carried>, Refused>> {
        let bytes = serde_json::to_vec(self).map_err(|why| Refused::new(why.to_string()));
        ready(bytes.map(|bytes| {
            Some(Carried {
                state: Opaque {
                    format: FORMAT.into(),
                    bytes: bytes.into(),
                },
                fds: Vec::new(),
                hold: Hold::default(),
            })
        }))
    }

    fn save(&self) -> Local<Result<Option<Opaque>, Refused>> {
        ready(Ok(None))
    }

    fn stop(&self, _: Stop) {}

    fn closed(&self, _: Gone) {}

    fn view(&self, open: OpenView) -> Local<Result<ViewStart, ViewFailed>> {
        if !open.formats.contains(&named(VT)) {
            return ready(Err(ViewFailed::NoFormat));
        }
        let older = open.up.and_then(|up| read_older(&up));
        let cut = self.with(older.unwrap_or(USUAL_HISTORY));
        ready(Ok(ViewStart::Shared { cut, adapt: None }))
    }
}

#[cfg(test)]
mod tests;
