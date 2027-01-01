//! The contract's fast way in against today's: one that is typed into fits
//! behind it with nothing added to a plain key. Timing it is for whoever
//! moves the real one.

use std::sync::{Arc, Mutex};
use std::thread::ThreadId;

use phux_core::block::Opaque;
use phux_creator_kit::toy::Echo;
use phux_protocol::input::key::{KeyAction, KeyEvent, ModSet, PhysicalKey};
use phux_resource::creator::{
    Body, Credits, Encoded, FastInput, FastPort, Inline, Input, InputAct, InputClass, InputEncoder,
    InputError, InputVerdict, LaneGuard, NotQueued, Prepared, Tag, TypedLine,
};
use phux_terminal_api::TerminalInput;
use phux_terminal_api::actor::{EncodedInputRequest, InputCreditPool};
use phux_terminal_api::input::{
    DirectWrite, InputPort, LaneAhead, LaneEncoder, OrderedInput, PreparedInput,
};
use tokio::sync::mpsc::error::TrySendError;

/// Today's port, with a writer that notes who wrote.
#[derive(Debug, Default)]
struct Today {
    fails: bool,
    wrote: Arc<Mutex<Vec<(ThreadId, String)>>>,
    queued: Arc<Mutex<Vec<EncodedInputRequest>>>,
    credits: InputCreditPool,
}

impl OrderedInput for Today {
    fn encoder(&self) -> Result<Box<dyn LaneEncoder>, phux_terminal_api::input::InputError> {
        Ok(Box::new(Plain(std::marker::PhantomData)))
    }

    fn credits(&self) -> InputCreditPool {
        self.credits.clone()
    }

    fn submit(
        &self,
        request: EncodedInputRequest,
    ) -> Result<(), TrySendError<EncodedInputRequest>> {
        self.queued.lock().unwrap().push(request);
        Ok(())
    }

    fn arm_lane(&self) -> Option<LaneAhead> {
        Some(LaneAhead::new(()))
    }

    fn try_inline(&self, input: &TerminalInput) -> DirectWrite {
        let TerminalInput::Key(KeyEvent {
            text: Some(text), ..
        }) = input
        else {
            return DirectWrite::Busy;
        };
        if self.fails {
            return DirectWrite::Handled;
        }
        let here = std::thread::current().id();
        self.wrote.lock().unwrap().push((here, text.clone()));
        DirectWrite::Wrote
    }
}

/// Its encoder is not `Send`, as the real one is not.
#[derive(Debug)]
struct Plain(std::marker::PhantomData<*const ()>);

impl LaneEncoder for Plain {
    fn is_closed(&self) -> bool {
        false
    }

    fn prepare(
        &mut self,
        input: &TerminalInput,
    ) -> Result<Option<PreparedInput>, phux_terminal_api::input::InputError> {
        let TerminalInput::Key(key) = input else {
            return Ok(None);
        };
        let bytes = key.text.clone().unwrap_or_else(|| "\r".to_owned());
        Ok(Some(PreparedInput::new(bytes.into_bytes(), true)))
    }

    fn prepare_batch(
        &mut self,
        _: &[TerminalInput],
        _: usize,
    ) -> Result<PreparedInput, phux_terminal_api::input::InputError> {
        Err(phux_terminal_api::input::InputError::LimitExceeded)
    }
}

/// Today's port behind the contract, as lane 3.3 will put it there. Every
/// method is one call further, on the same thread.
#[derive(Debug)]
struct Behind {
    port: InputPort,
    credits: Credits,
}

/// One key as this test writes it: its text, or nothing for Enter.
fn key(body: &Body) -> TerminalInput {
    let text = std::str::from_utf8(body).unwrap();
    TerminalInput::Key(KeyEvent {
        action: KeyAction::Press,
        key: if text.is_empty() {
            PhysicalKey::Enter
        } else {
            PhysicalKey::A
        },
        mods: ModSet::empty(),
        consumed_mods: ModSet::empty(),
        composing: false,
        text: (!text.is_empty()).then(|| text.to_owned()),
        unshifted_codepoint: None,
    })
}

impl FastInput for Behind {
    fn classify(&self, input: &Input) -> InputClass {
        InputClass {
            act: InputAct::Typed,
            line: if input.body.is_empty() {
                TypedLine::Closes
            } else {
                TypedLine::Opens
            },
        }
    }

    fn try_inline(&self, input: &Input) -> (InputClass, Inline) {
        let did = match self.port.try_inline(&key(&input.body)) {
            DirectWrite::Wrote => Inline::Wrote,
            // Today's port says this for a line it refused and for a write
            // that failed half way, and not which: so nobody knows.
            DirectWrite::Handled => Inline::Handled(InputVerdict::Unknown),
            DirectWrite::Busy => Inline::Busy,
        };
        (self.classify(input), did)
    }

    fn arm_lane(&self) -> Option<LaneGuard> {
        self.port.arm_lane().map(LaneGuard::new)
    }

    fn encoder(&self) -> Result<Box<dyn InputEncoder>, InputError> {
        let encoder = self.port.encoder();
        let encoder = encoder.map_err(|error| InputError::Other(error.to_string()))?;
        Ok(Box::new(Encoder(encoder)))
    }

    fn credits(&self) -> Credits {
        self.credits.clone()
    }

    fn submit(&self, request: Encoded) -> Result<(), NotQueued> {
        let bytes = request.input.body.to_vec();
        let mut today = EncodedInputRequest::legacy_probe(bytes, request.input.echoes);
        today.lane_ahead = request.ahead.map(LaneAhead::new);
        self.port.submit(today).unwrap();
        Ok(())
    }
}

#[derive(Debug)]
struct Encoder(Box<dyn LaneEncoder>);

impl InputEncoder for Encoder {
    fn is_closed(&self) -> bool {
        self.0.is_closed()
    }

    fn prepare(&mut self, input: &Input) -> Result<Option<Prepared>, InputError> {
        let prepared = self.0.prepare(&key(&input.body));
        let prepared = prepared.map_err(|error| InputError::Other(error.to_string()))?;
        Ok(prepared.map(|prepared| {
            let request = prepared.into_request();
            Prepared {
                body: request.bytes.into(),
                echoes: request.echo_probe,
            }
        }))
    }

    fn prepare_batch(&mut self, _: &[Input], _: usize) -> Result<Prepared, InputError> {
        Err(InputError::TooLarge)
    }
}

fn typed(format: &Tag, text: &'static str) -> Input {
    Input {
        format: format.clone(),
        body: Body::from(text.as_bytes()),
        act: InputAct::Typed,
        operation: None,
        quiet_ms: None,
        for_reader: None,
    }
}

#[test]
fn todays_input_port_fits_behind_the_contract_without_a_thread_hop() {
    let today = Today::default();
    let (wrote, queued) = (today.wrote.clone(), today.queued.clone());
    let fast = FastPort::new(Behind {
        port: InputPort::new(today),
        credits: Credits::new(64),
    });
    let format: Tag = "key/1".parse().unwrap();
    assert_eq!(fast.try_inline(&typed(&format, "a")).1, Inline::Wrote);
    let here = std::thread::current().id();
    assert_eq!(*wrote.lock().unwrap(), [(here, "a".to_owned())]);

    // Enter takes the lane, and what guards the order goes with it.
    let enter = typed(&format, "");
    let (class, did) = fast.try_inline(&enter);
    assert_eq!((class.line, did), (TypedLine::Closes, Inline::Busy));
    let ahead = fast.arm_lane();
    let mut encoder = fast.encoder().unwrap();
    let mut request = Encoded::from(encoder.prepare(&enter).unwrap().unwrap());
    request.ahead = ahead;
    fast.submit(request).unwrap();
    let request = queued.lock().unwrap().remove(0);
    assert_eq!(request.bytes, "\r");
    assert!(request.lane_ahead.is_some());
    assert!(fast.same_run(&fast.clone()));
}

/// A write that failed is not one that was delivered.
#[test]
fn a_failed_inline_write_is_never_called_taken() {
    let today = Today {
        fails: true,
        ..Today::default()
    };
    let fast = FastPort::new(Behind {
        port: InputPort::new(today),
        credits: Credits::new(64),
    });
    let format: Tag = "key/1".parse().unwrap();
    let (_, did) = fast.try_inline(&typed(&format, "a"));
    assert_eq!(did, Inline::Handled(InputVerdict::Unknown));
}

/// Options are the creator's, so this build prints none of them.
#[test]
fn printing_options_shows_only_their_size() {
    let options: Opaque = Echo::options("TOKEN=hunter2");
    assert_eq!(format!("{options:?}"), "Opaque(toy.echo/1, 13 bytes)");
}
