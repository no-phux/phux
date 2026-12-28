//! Blood owns the protocol. The worker owns the authenticated transport and
//! retains only the platform signer across the native boundary.
use std::ffi::{c_char, c_void};
use std::ptr;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use phux_client_runtime::connection::{Way, WayError};
use phux_protocol::wire::frame::MAX_FRAME_LEN;
use phux_protocol::wire::framing::{LENGTH_PREFIX_LEN, check_frame};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};

use super::ffi::{attempt, parse_configuration};
use super::identity::optional_signer;

mod pipe;

// Bound both tiny-frame floods and queues of large terminal snapshots.
const FRAMES: usize = 64;
const BYTES: usize = MAX_FRAME_LEN as usize + LENGTH_PREFIX_LEN;

const DIAL: Duration = Duration::from_secs(15);

/// Whether another try is of no use, and what to say. Never what the peer
/// said, nor an error that may have a credential in it.
const fn why_it_ended(why: &WayError) -> (bool, &'static str) {
    match why {
        WayError::Refused(_) => (true, "The server refused the connection."),
        WayError::Nonsense(_) => (true, "The server sent an invalid frame."),
        WayError::Broke(_) => (false, "The connection failed."),
    }
}

struct Frame {
    bytes: Bytes,
    _budget: OwnedSemaphorePermit,
}

enum Event {
    Connected,
    Received(Frame),
    Ended(isize, &'static str),
}

struct Phone {
    outgoing: mpsc::Sender<Frame>,
    budget: Arc<Semaphore>,
    events: mpsc::Receiver<Event>,
    borrowed: Bytes,
}

struct Worker {
    outgoing: mpsc::Receiver<Frame>,
    events: mpsc::Sender<Event>,
}

fn channels() -> (Phone, Worker) {
    let (send, outgoing) = mpsc::channel(FRAMES);
    let (events, receive) = mpsc::channel(FRAMES);
    let phone = Phone {
        outgoing: send,
        budget: Arc::new(Semaphore::new(BYTES)),
        events: receive,
        borrowed: Bytes::new(),
    };
    (phone, Worker { outgoing, events })
}

impl Worker {
    async fn pump(&mut self, mut way: Way) -> Result<(), WayError> {
        let budget = Arc::new(Semaphore::new(BYTES));
        if self.events.send(Event::Connected).await.is_err() {
            return Ok(());
        }
        loop {
            tokio::select! {
                frame = self.outgoing.recv() => {
                    let Some(frame) = frame else { return Ok(()) };
                    way.queue(frame.bytes);
                    way.flush().await?;
                }
                read = way.next() => {
                    let Some(bytes) = read? else { return Ok(()) };
                    // Way delivers validated, length-prefixed frames.
                    let permit = budget.clone().acquire_many_owned(bytes.len() as u32).await;
                    let Ok(_budget) = permit else { return Ok(()) };
                    let event = Event::Received(Frame { bytes, _budget });
                    if self.events.send(event).await.is_err() {
                        return Ok(());
                    }
                }
            }
        }
    }

    async fn run(mut self, dial: impl Future<Output = Result<Way, WayError>>) {
        let events = self.events.clone();
        let transfer = async {
            let way = dial.await?;
            self.pump(way).await
        };
        let result = tokio::select! {
            biased;
            () = events.closed() => return,
            result = transfer => result,
        };
        self.outgoing.close();
        let end = match &result {
            Ok(()) => Event::Ended(-1, "The connection closed."),
            Err(why) => {
                let (is_final, said) = why_it_ended(why);
                Event::Ended(if is_final { -3 } else { -1 }, said)
            }
        };
        let _ = events.send(end).await;
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn phux_blood_way_open(
    config: *const c_char,
    identity: *mut c_void,
) -> *mut c_void {
    attempt(|| {
        // SAFETY: Bridge.h borrows both inputs until open returns.
        let config = unsafe { parse_configuration(config)? };
        let target = config.target_with_identity(unsafe { optional_signer(identity) })?;
        let (phone, worker) = channels();
        std::thread::Builder::new()
            .name("blood-way".into())
            .spawn(move || {
                if let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    runtime.block_on(worker.run(Way::dial(&target, DIAL)));
                }
            })
            .map_err(|_| "Could not start the connection worker.")?;
        Ok(Box::into_raw(Box::new(phone)).cast())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn phux_blood_way_send(
    handle: *mut c_void,
    data: *const u8,
    length: usize,
) -> i32 {
    attempt(|| {
        if data.is_null() || length > BYTES {
            return Err("Invalid frame.".into());
        }
        // SAFETY: Bridge.h borrows the handle and readable bytes for this call.
        let phone = unsafe { handle.cast::<Phone>().as_ref() }.ok_or("Missing connection.")?;
        let bytes = unsafe { std::slice::from_raw_parts(data, length) };
        check_frame(bytes).map_err(|_| "Expected one complete frame.")?;
        let slot = match phone.outgoing.try_reserve() {
            Ok(slot) => slot,
            Err(mpsc::error::TrySendError::Full(())) => return Ok(Some(0)),
            Err(mpsc::error::TrySendError::Closed(())) => return Err("Connection closed.".into()),
        };
        let Ok(permit) = phone.budget.clone().try_acquire_many_owned(length as u32) else {
            return Ok(Some(0));
        };
        slot.send(Frame {
            bytes: Bytes::copy_from_slice(bytes),
            _budget: permit,
        });
        Ok(Some(1))
    })
    .unwrap_or(-1)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn phux_blood_way_poll(handle: *mut c_void, data: *mut *const u8) -> isize {
    // attempt's default is None, distinct from idle.
    attempt(|| {
        // SAFETY: Bridge.h requires serialized access and a writable out pointer.
        let data = unsafe { data.as_mut() }.ok_or("Missing frame output.")?;
        *data = ptr::null();
        let phone = unsafe { handle.cast::<Phone>().as_mut() }.ok_or("Missing connection.")?;
        phone.borrowed = Bytes::new();
        match phone.events.try_recv() {
            Ok(Event::Connected) => Ok(Some(-2)),
            Ok(Event::Received(frame)) => {
                phone.borrowed = frame.bytes;
                *data = phone.borrowed.as_ptr();
                Ok(Some(phone.borrowed.len() as isize))
            }
            Ok(Event::Ended(code, message)) => {
                super::ffi::set_error(message.into());
                Ok(Some(code))
            }
            Err(mpsc::error::TryRecvError::Empty) => Ok(Some(0)),
            Err(mpsc::error::TryRecvError::Disconnected) => {
                Err("Connection worker stopped.".into())
            }
        }
    })
    .unwrap_or(-1)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn phux_blood_way_close(handle: *mut c_void) {
    if !handle.is_null() {
        // SAFETY: Bridge.h consumes this unique handle once. Dropping the
        // receiver cancels even a dial or a write blocked on the network.
        drop(unsafe { Box::from_raw(handle.cast::<Phone>()) });
    }
}

#[cfg(test)]
mod tests;
