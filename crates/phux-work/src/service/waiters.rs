//! Requests parked until mail arrives for their reader.
//!
//! The keeper serves one connection at a time, so a wait cannot block it.
//! Instead the waiting connection is kept here, polled only for hang-up, and
//! answered when a send may have given it mail, when its deadline passes,
//! or never if its client leaves first. Taking marks what it returns, so two
//! waiters for one reader never both receive a message. A take whose reply
//! cannot be written is released at once: mail provably not handed over is
//! never counted as delivered.

use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use super::reply;
use crate::coord::{Mail, ReleaseMail, SettleMail, WaitMail};
use crate::error::Error;
use crate::id::OperationId;
use crate::store::Store;
use crate::wire::Response;

struct Waiter {
    stream: UnixStream,
    wait: WaitMail,
    deadline: Instant,
    receipt: Option<OperationId>,
    recheck: Option<Instant>,
}

/// An abandoned lease can expire without a new send or release.
const RECHECK: Duration = Duration::from_secs(15);

impl Waiter {
    fn poll_mail(&self, store: &mut Store) -> bool {
        match store.take_mail_with_receipt(&self.wait, self.receipt) {
            Ok(mail) if mail.is_empty() => true,
            result => {
                hand_over(&self.stream, &self.wait.reader, self.receipt, result, store);
                false
            }
        }
    }
}

/// Every parked wait, oldest first.
#[derive(Default)]
pub(super) struct Waiters(Vec<Waiter>);

impl Waiters {
    /// Answer `wait` now when it has mail, fails, or does not wait;
    /// otherwise park it.
    pub(super) fn admit(
        &mut self,
        stream: &UnixStream,
        wait: WaitMail,
        receipt: Option<OperationId>,
        store: &mut Store,
    ) {
        match store.take_mail_with_receipt(&wait, receipt) {
            Ok(mail) if mail.is_empty() && wait.timeout_ms > 0 => match stream.try_clone() {
                Ok(stream) => self.0.push(Waiter {
                    deadline: Instant::now() + Duration::from_millis(wait.timeout_ms),
                    stream,
                    wait,
                    receipt,
                    recheck: receipt.map(|_| Instant::now() + RECHECK),
                }),
                Err(err) => {
                    let _ = reply(stream, &Response::Fault(Error::from(err).into()));
                }
            },
            result => hand_over(stream, &wait.reader, receipt, result, store),
        }
    }

    /// Answer every waiter that now has mail, in the order they arrived.
    pub(super) fn wake(&mut self, store: &mut Store) {
        self.0.retain(|waiter| waiter.poll_mail(store));
    }

    /// Answer every waiter whose deadline has passed with no mail.
    pub(super) fn expire(&mut self, now: Instant, store: &mut Store) {
        self.0.retain_mut(|waiter| {
            if waiter.deadline <= now {
                let _ = reply(&waiter.stream, &Response::Mail(Vec::new()));
                return false;
            }
            if waiter.recheck.is_some_and(|recheck| recheck <= now) {
                waiter.recheck = Some(now + RECHECK);
                return waiter.poll_mail(store);
            }
            true
        });
    }

    /// Drop the waiters at `gone` (indices into [`Self::streams`]), whose
    /// clients hung up. Nothing was taken for them.
    pub(super) fn forget(&mut self, gone: &[usize]) {
        let mut index = 0;
        self.0.retain(|_| {
            let keep = !gone.contains(&index);
            index += 1;
            keep
        });
    }

    pub(super) fn next_deadline(&self) -> Option<Instant> {
        self.0
            .iter()
            .map(|waiter| {
                waiter
                    .recheck
                    .map_or(waiter.deadline, |at| at.min(waiter.deadline))
            })
            .min()
    }

    pub(super) const fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn into_streams(self) -> impl Iterator<Item = UnixStream> {
        self.0.into_iter().map(|waiter| waiter.stream)
    }

    pub(super) fn streams(&self) -> impl Iterator<Item = &UnixStream> {
        self.0.iter().map(|waiter| &waiter.stream)
    }
}

/// Reply with what a take returned, and release it if the reply is lost.
fn hand_over(
    stream: &UnixStream,
    reader: &str,
    receipt: Option<OperationId>,
    result: Result<Vec<Mail>, Error>,
    store: &mut Store,
) {
    let mail = match result {
        Ok(mail) => mail,
        Err(err) => {
            let _ = reply(stream, &Response::Fault(err.into()));
            return;
        }
    };
    let ids = mail.iter().map(|message| message.id).collect();
    if reply(stream, &Response::Mail(mail)).is_err() {
        // The release is best effort: a store failure here leaves the mail
        // unread in the inbox, never lost.
        if let Some(receipt) = receipt {
            let _ = store.settle_mail(&SettleMail {
                reader: reader.to_owned(),
                receipt,
                delivered: false,
            });
        } else {
            let _ = store.release_mail(&ReleaseMail {
                reader: reader.to_owned(),
                ids,
            });
        }
    }
}

#[cfg(test)]
mod tests {

    use std::os::unix::net::UnixStream;

    use crate::Store;
    use crate::coord::{SendMail, WaitMail};
    use crate::id::OperationId;

    #[test]
    fn a_take_whose_reply_cannot_be_written_is_released() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(&dir.path().join("work").join("work-v1.sqlite")).unwrap();
        store
            .send_mail(&SendMail {
                thread: "t".into(),
                from: "a".into(),
                to: vec!["@730".into()],
                body: "kept".into(),
                operation_id: OperationId::generate().unwrap(),
            })
            .unwrap();
        let (keeper_end, client_end) = UnixStream::pair().unwrap();
        drop(client_end);
        let wait = WaitMail {
            reader: "@730".into(),
            timeout_ms: 0,
            limit: 0,
        };
        super::Waiters::default().admit(&keeper_end, wait.clone(), None, &mut store);
        assert_eq!(
            store.take_mail(&wait).unwrap().len(),
            1,
            "the lost reply's take was released"
        );
    }
}
