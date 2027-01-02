//! The streams: what goes between their owners and the endpoint.

use std::sync::Arc;

use super::Driver;
use super::conns::{Hold, held};
use crate::Error;
use crate::ffi::{Refused, Sent};
use crate::stream::{End, Shared, Stream, lock};

/// What a stream is reset with when nobody takes it.
const BUSY: u16 = u16::MAX;

impl Driver {
    pub(super) fn open(&mut self, hold: &Arc<Hold>) -> Result<Result<Stream, Error>, Refused> {
        if !self.conns.contains_key(&hold.conn) {
            return Ok(Err(Error::Ended));
        }
        match self.core.open(hold.conn) {
            Ok(stream) => Ok(self
                .stream((hold.conn, stream), Arc::clone(hold))
                .ok_or(Error::Ended)),
            Err(trapped @ Refused::Trapped(_)) => Err(trapped),
            Err(Refused::Code { .. }) => Ok(Err(Error::Ended)),
        }
    }

    pub(super) fn stream(&mut self, key: (u64, u16), hold: Arc<Hold>) -> Option<Stream> {
        let driver = self.itself.upgrade()?;
        let state = Shared::default();
        self.streams.insert(key, Arc::clone(&state));
        Some(Stream::new(state, key, driver, hold))
    }

    /// Does what a stream's owner wants of it.
    pub(super) fn touched(&mut self, key: (u64, u16)) -> Result<(), Refused> {
        let Some(shared) = self.streams.get(&key).map(Arc::clone) else {
            return Ok(());
        };
        let (conn, stream) = key;
        let now = self.now();
        let mut state = lock(&shared);
        state.seen();
        if let Some(code) = state.reset {
            self.streams.remove(&key);
            return self.core.reset(conn, stream, code, now);
        }
        let read = std::mem::take(&mut state.read);
        if read > 0 {
            self.core.credit(conn, stream, read, now)?;
        }
        while let Some(frame) = state.outgoing.front() {
            match self.core.send(conn, stream, frame, now) {
                Ok(Sent::Taken) => {
                    state.waiting -= frame.len();
                    state.outgoing.pop_front();
                }
                Ok(Sent::Later) => {
                    self.full.insert(key);
                    break;
                }
                Err(trapped @ Refused::Trapped(_)) => return Err(trapped),
                Err(Refused::Code { .. }) => state.ended(End::Lost),
            }
        }
        state.wake_writer();
        if state.finish && state.outgoing.is_empty() {
            self.core.finish(conn, stream, now)?;
            if state.dropped && state.end.is_some() {
                self.streams.remove(&key);
            }
        }
        Ok(())
    }

    /// Somebody else opened a stream.
    pub(super) fn opened(&mut self, key: (u64, u16)) -> Result<(), Refused> {
        if self.streams.contains_key(&key) {
            return Ok(());
        }
        let itself = self.itself.clone();
        let hold = self
            .conns
            .get_mut(&key.0)
            .and_then(|conn| held(key.0, conn, &itself));
        let free = self.config.accepts.then(|| self.opened.clone());
        if let Some(hold) = hold
            && let Some(free) = free
            && let Ok(place) = free.try_reserve()
            && let Some(stream) = self.stream(key, hold)
        {
            place.send(stream);
            return Ok(());
        }
        let now = self.now();
        self.core.reset(key.0, key.1, BUSY, now)
    }

    pub(super) fn data(&mut self, key: (u64, u16), data: &[u8]) -> Result<(), Refused> {
        let Some(shared) = self.streams.get(&key) else {
            return Ok(());
        };
        if lock(shared).came(data) {
            return Ok(());
        }
        let now = self.now();
        self.core.credit(key.0, key.1, data.len() as u64, now)
    }

    pub(super) fn ended(&mut self, key: (u64, u16), end: End) {
        let Some(shared) = self.streams.get(&key).map(Arc::clone) else {
            return;
        };
        let mut state = lock(&shared);
        state.ended(end);
        if end != End::Finished || (state.dropped && state.outgoing.is_empty()) {
            self.streams.remove(&key);
            self.full.remove(&key);
        }
    }
}
