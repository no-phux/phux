//! What a person does in a tile.

use std::time::{Duration, Instant};

use phux_protocol::input::InputEvent;
use phux_protocol::v2::terminal::read_event;
use phux_resource::creator::{Input, InputVerdict, Report};

use crate::tile::{Said, Voice};

/// When somebody typed last.
#[derive(Debug, Default)]
pub struct Hands {
    typed: Option<Instant>,
}

impl Hands {
    /// The event that is to be carried out now, if it is one. Whoever sent it
    /// is told.
    pub fn takes(&mut self, input: &Input, voice: &Voice) -> Option<InputEvent> {
        let (event, verdict) = match self.reads(input) {
            Ok(event) => (Some(event), InputVerdict::Taken),
            Err(verdict) => (None, verdict),
        };
        if let Some(operation) = input.operation {
            voice.say(Said::Report(Report::InputTaken { operation, verdict }));
        }
        event
    }

    fn reads(&mut self, input: &Input) -> Result<InputEvent, InputVerdict> {
        let Some(event) = read_event(&input.body.0) else {
            return Err(InputVerdict::Refused {
                why: "that is no key and no pointer".to_owned(),
            });
        };
        let now = Instant::now();
        let quiet = input.quiet_ms.map(|ms| Duration::from_millis(ms.into()));
        if quiet.is_some_and(|quiet| self.typed.is_some_and(|at| now - at < quiet)) {
            return Err(InputVerdict::NotTaken);
        }
        if matches!(event, InputEvent::Key(_)) {
            self.typed = Some(now);
        }
        Ok(event)
    }
}
