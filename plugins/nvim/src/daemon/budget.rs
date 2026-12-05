//! One reservation follows input from BEFORE socket allocation through parser
//! carry, event queue, decoded delivery and its processing fence.
use std::sync::{Arc, Mutex};

pub const MAX_BYTES: usize = 256 * 1024;
pub const MAX_BATCHES: usize = 64;

#[derive(Default)]
struct Usage {
    bytes: usize,
    batches: usize,
    closed: bool,
    peak_bytes: usize,
    peak_batches: usize,
}

#[derive(Clone, Default)]
pub(super) struct Budget(Arc<Mutex<Usage>>);

#[derive(Clone)]
pub(super) struct Permit(Arc<Reservation>);

struct Reservation {
    budget: Budget,
    bytes: usize,
}

impl Budget {
    #[cfg(test)]
    pub fn retained(&self) -> (usize, usize) {
        let usage = self.0.lock().expect("budget lock");
        (usage.bytes, usage.batches)
    }

    pub fn high_water(&self) -> (usize, usize) {
        let usage = self.0.lock().expect("budget lock");
        (usage.peak_bytes, usage.peak_batches)
    }

    /// Err(true) is the single overflow notification; subsequent readers stop
    /// without filling the independent Neovim/control event lane with errors.
    pub fn reserve(&self, bytes: usize) -> Result<Permit, bool> {
        let mut usage = self.0.lock().expect("budget lock");
        if usage.closed {
            return Err(false);
        }
        if usage.batches == MAX_BATCHES || bytes > MAX_BYTES - usage.bytes {
            usage.closed = true;
            return Err(true);
        }
        usage.bytes += bytes;
        usage.batches += 1;
        usage.peak_bytes = usage.peak_bytes.max(usage.bytes);
        usage.peak_batches = usage.peak_batches.max(usage.batches);
        Ok(Permit(Arc::new(Reservation {
            budget: self.clone(),
            bytes,
        })))
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        let mut usage = self.budget.0.lock().expect("budget lock");
        usage.bytes -= self.bytes;
        usage.batches -= 1;
    }
}

impl std::fmt::Debug for Permit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Permit").field(&self.0.bytes).finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reservation_spans_queue_parser_and_delivery_clones() {
        let budget = Budget::default();
        let reader = budget.reserve(MAX_BYTES).unwrap();
        let parser = reader.clone();
        let delivery = reader.clone();
        drop(reader);
        drop(parser);
        assert_eq!(budget.0.lock().unwrap().bytes, MAX_BYTES);
        drop(delivery);
        assert_eq!(budget.0.lock().unwrap().bytes, 0);
        assert!(budget.reserve(MAX_BYTES).is_ok());
    }
    #[test]
    fn byte_and_batch_overflow_are_terminal_and_notify_once() {
        for bytes in [1, MAX_BYTES / 2] {
            let budget = Budget::default();
            let mut held = Vec::new();
            while let Ok(permit) = budget.reserve(bytes) {
                held.push(permit);
            }
            let usage = budget.0.lock().unwrap();
            assert!(usage.bytes <= MAX_BYTES);
            assert!(usage.batches <= MAX_BATCHES);
            drop(usage);
            assert!(matches!(budget.reserve(1), Err(false)));
            drop(held);
            assert!(matches!(budget.reserve(1), Err(false)));
        }
    }
}
