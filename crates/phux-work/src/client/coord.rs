//! Mail and claims over the same [`Client`].

use super::{Client, Patience, REPLY_TIMEOUT};
use crate::coord::{
    AckMail, Claim, ClaimFilter, ClaimOutcome, Mail, ReadMail, ReleaseClaim, ReleaseMail,
    RenewClaim, SendMail, Sent, SettleMail, TakeClaim, WaitMail,
};
use crate::error::Error;
use crate::id::OperationId;
use crate::wire::Request;
use std::time::Duration;

impl Client {
    /// Send a message. See [`crate::Store::send_mail`].
    pub fn send_mail(&self, request: SendMail) -> Result<Sent, Error> {
        reply!(self.call(Request::SendMail(request))?, Sent)
    }

    /// A reader's mail. See [`crate::Store::read_mail`].
    pub fn read_mail(&self, request: ReadMail) -> Result<Vec<Mail>, Error> {
        reply!(self.call(Request::ReadMail(request))?, Mail)
    }

    /// Acknowledge a message. See [`crate::Store::ack_mail`].
    ///
    /// # Errors
    ///
    /// [`Error::Keeper`] when no keeper answers, and [`Error::NoMail`].
    pub fn ack_mail(&self, request: AckMail) -> Result<Mail, Error> {
        reply!(self.call(Request::AckMail(request))?, Acked)
    }

    /// Take the reader's undelivered mail, waiting up to the request's
    /// timeout for some to arrive. The keeper holds the request open; an
    /// empty result means the deadline passed. See [`crate::Store::take_mail`].
    pub fn wait_mail(&self, request: WaitMail) -> Result<Vec<Mail>, Error> {
        self.wait_mail_bound(request, None, None)
    }

    /// [`Client::wait_mail`], abandoned without taking anything as soon as
    /// `lifeline` (the read end of a pipe the caller's parent holds open)
    /// closes. A wait whose parent died cannot take the next message.
    ///
    /// # Errors
    ///
    /// [`Error::Keeper`] when no keeper answers, or once the lifeline closes.
    pub fn wait_mail_while(
        &self,
        request: WaitMail,
        lifeline: std::os::fd::BorrowedFd<'_>,
    ) -> Result<Vec<Mail>, Error> {
        self.wait_mail_bound(request, None, Some(lifeline))
    }

    /// Wait for mail under a receipt that expires unless the harness settles it.
    pub fn wait_leased_mail(
        &self,
        request: WaitMail,
        receipt: OperationId,
        lifeline: Option<std::os::fd::BorrowedFd<'_>>,
    ) -> Result<Vec<Mail>, Error> {
        self.wait_mail_bound(request, Some(receipt), lifeline)
    }

    fn wait_mail_bound(
        &self,
        wait: WaitMail,
        receipt: Option<OperationId>,
        lifeline: Option<std::os::fd::BorrowedFd<'_>>,
    ) -> Result<Vec<Mail>, Error> {
        let patience = Patience {
            reply: Duration::from_millis(wait.timeout_ms).saturating_add(REPLY_TIMEOUT),
            lifeline,
        };
        let request = match receipt {
            Some(receipt) => Request::WaitLeasedMail { wait, receipt },
            None => Request::WaitMail(wait),
        };
        reply!(self.call_within(request, patience)?, Mail)
    }

    /// Return taken mail to the reader's undelivered mail. See
    /// [`crate::Store::release_mail`].
    pub fn release_mail(&self, request: ReleaseMail) -> Result<u64, Error> {
        reply!(self.call(Request::ReleaseMail(request))?, Released)
    }

    /// Confirm admission to the harness or release a batch that was refused.
    pub fn settle_mail(&self, request: SettleMail) -> Result<u64, Error> {
        reply!(self.call(Request::SettleMail(request))?, Released)
    }

    /// Acquire a new lease. See [`crate::Store::take_claim`].
    pub fn take_claim(&self, request: TakeClaim) -> Result<ClaimOutcome, Error> {
        reply!(self.call(Request::TakeClaim(request))?, ClaimOutcome)
    }

    /// Renew a live lease. See [`crate::Store::renew_claim`].
    ///
    /// # Errors
    ///
    /// [`Error::Keeper`] when no keeper answers, and [`Error::NoClaim`] for a stale receipt.
    pub fn renew_claim(&self, request: RenewClaim) -> Result<Vec<Claim>, Error> {
        reply!(self.call(Request::RenewClaim(request))?, Claims)
    }

    /// Release claims. See [`crate::Store::release_claim`].
    pub fn release_claim(&self, request: ReleaseClaim) -> Result<u64, Error> {
        reply!(self.call(Request::ReleaseClaim(request))?, Released)
    }

    /// Live claims. See [`crate::Store::claims`].
    pub fn claims(&self, filter: ClaimFilter) -> Result<Vec<Claim>, Error> {
        reply!(self.call(Request::Claims(filter))?, Claims)
    }
}
