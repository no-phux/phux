//! What a client hears of its own request.

use phux_core::Stamp;
use phux_core::block::{Applied, Block, BlockKey, Delta, Home, Model, Record, Refusal, Rule};
use phux_protocol::v2 as wire;
use phux_protocol::v2::server::{Failed, Failure};
use phux_protocol::wire::frame::ErrorCode;

use super::convert;
use super::given::{Ground, HIDDEN_IN_THE_WAY, NotDone, Unfit};
use super::seen::{Seen, Viewer};

/// The answer to a request that was carried out, now or before.
///
/// `after` is the model with it. A viewer hears of no session it can't see.
/// For one answered again, `views` is empty, and `run` is left out: the
/// first answer is kept without them, and the runs of now may be another's.
///
/// # Errors
///
/// [`No`] for one answered again when what it made is hidden from its sender
/// now. It says that nobody can tell what became of it, and never that
/// nothing happened: whoever believed that would ask for it once more.
pub fn applied(done: &Applied, after: &Model, viewer: &Viewer<'_>) -> Result<wire::Applied, No> {
    let reply = &done.reply;
    let seen = Seen {
        model: after,
        viewer,
    };
    let session = reply
        .session
        .filter(|key| !seen.hides(&Record::Session(*key)));
    if done.replayed {
        let blocks = reply.blocks.iter().map(|one| Record::Block(one.block));
        let tabs = reply.tabs.iter().copied().map(Record::Tab);
        if session != reply.session || blocks.chain(tabs).any(|made| seen.hides(&made)) {
            return Err(No::unknown(
                "result_hidden",
                "what this request did can't be shown to you any more",
            ));
        }
    }
    let made = reply.blocks.iter().map(|opened| {
        let block = after.block(opened.block).filter(|_| !done.replayed);
        let run = block.and_then(|block| block.run.as_ref());
        wire::Made {
            block: block_ref(opened.block, after),
            alias: wire::Alias(opened.alias.0),
            run: run.map(|run| wire::RunId(run.id.0)),
        }
    });
    let views = done
        .transition
        .deltas
        .iter()
        .filter_map(|delta| match delta {
            Delta::PutSession(row) if viewer.sees_session(row.key) => Some(wire::ViewAt {
                session: convert::session(row.key),
                view: row.view,
            }),
            _ => None,
        });
    let closing = reply.closing.map(|closing| wire::Closing {
        close: convert::operation(closing.close),
        until: convert::stamp(closing.until),
    });
    Ok(wire::Applied {
        operation: convert::operation(done.operation),
        again: done.replayed,
        blocks: made.map(Into::into).collect(),
        tabs: reply.tabs.iter().copied().map(convert::tab).collect(),
        session: session.map(convert::session),
        views: views.map(Into::into).collect(),
        closing: closing.map(Into::into),
        is_close: None,
        extra: wire::Extra::new(),
    })
}

/// A block, with the host it runs on.
pub(super) const fn reference(block: &Block, model: &Model) -> wire::BlockRef {
    let host = match &block.home {
        Home::On(host) => *host,
        Home::Here | Home::Unmatched { .. } => model.host(),
    };
    wire::BlockRef {
        host: convert::host(host),
        block: convert::block(block.key),
    }
}

/// Why something was not done, before it is put in an `ERROR`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct No {
    /// What kind of failure.
    pub code: ErrorCode,
    /// What to tell a person.
    pub message: String,
    /// What to tell a program.
    pub refusal: Box<wire::Refusal>,
    /// What that promises. Only [`Failure::Refused`] says that nothing
    /// happened.
    pub outcome: Failure,
}

impl No {
    /// Say that nothing happened, for `reason`, a word a program can compare.
    #[must_use]
    pub fn new(code: ErrorCode, reason: &str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            refusal: Box::new(wire::Refusal {
                reason: reason.to_owned(),
                why: Vec::new(),
                blocks: Vec::new(),
                tabs: Vec::new(),
                held_by: None,
                again_in_ms: None,
                extra: wire::Extra::new(),
            }),
            outcome: Failure::Refused,
        }
    }

    /// Say that nobody can tell whether it happened.
    fn unknown(reason: &str, message: &str) -> Self {
        Self {
            outcome: Failure::Unknown,
            ..Self::new(ErrorCode::PreconditionFailed, reason, message)
        }
    }

    /// The server keeps this operation as used, and has no answer to it: it
    /// could not read the one it had, or it was a request of 1.x.
    #[must_use]
    pub fn used() -> Self {
        let message = "this was asked before, and what became of it is not known any more";
        Self::unknown("answer_lost", message)
    }

    /// The `ERROR` for the request it answers.
    #[must_use]
    pub fn failed(self, request: Option<u32>, operation: Option<wire::OperationId>) -> Failed {
        Failed {
            request_id: request,
            code: self.code,
            message: self.message,
            refusal: Some(self.refusal),
            outcome: Some(self.outcome),
            operation,
        }
    }

    /// Why a request was not done. `ground` is what it met, and `now` is when.
    #[must_use]
    pub fn not_done(why: &NotDone, ground: &Ground<'_>, now: Stamp) -> Self {
        match why {
            NotDone::Unfit(why) => why.into(),
            NotDone::Refused(why) => {
                let model = ground.model;
                let viewer = ground.viewer.asking_as(ground.caller.block, model);
                Self::refused(why, model, &viewer, now)
            }
        }
    }

    /// Core refused a request. `model` is as it was, and `now` is when.
    ///
    /// Everything the request named itself was found and is seen
    /// ([`super::Asked::carry_out`]). So whatever else is hidden, or gone, core
    /// came upon on its own, and it is not named.
    #[must_use]
    pub fn refused(why: &Refusal, model: &Model, viewer: &Viewer<'_>, now: Stamp) -> Self {
        // It was done, by this sender with other words, or by another.
        if matches!(why, Refusal::Reused) {
            return Self::unknown("operation_reused", &why.to_string());
        }
        let seen = Seen { model, viewer };
        let named = named(why);
        if !viewer.sees_all() && !named.iter().all(|record| seen.has(record)) {
            let (code, reason) = word(why);
            return Self::new(code, reason, HIDDEN_IN_THE_WAY);
        }
        let (code, reason) = word(why);
        let mut no = Self::new(code, reason, why.to_string());
        for record in named {
            match record {
                Record::Block(key) => no.refusal.blocks.push(block_ref(key, model)),
                Record::Tab(key) => no.refusal.tabs.push(convert::tab(key)),
                _ => {}
            }
        }
        if let Refusal::TooEarly(until) = why {
            let left = until.as_millis().saturating_sub(now.as_millis());
            no.refusal.again_in_ms = Some(u32::try_from(left).unwrap_or(u32::MAX));
        }
        no
    }
}

impl From<&Unfit> for No {
    fn from(why: &Unfit) -> Self {
        let (code, reason) = match why {
            Unfit::Options { .. } => (ErrorCode::InvalidCommand, "wrong_options"),
            Unfit::Digest(_) => (ErrorCode::InvalidCommand, "wrong_digest"),
            Unfit::Missing(_) => (ErrorCode::NotFound, "not_found"),
            Unfit::ChosenKey | Unfit::ForeignId => (ErrorCode::PermissionDenied, "not_allowed"),
            Unfit::NameTaken => (ErrorCode::PreconditionFailed, "name_taken"),
            Unfit::Mismatch(_) => (ErrorCode::InternalError, "internal"),
        };
        Self::new(code, reason, why.to_string())
    }
}

fn block_ref(key: BlockKey, model: &Model) -> wire::BlockRef {
    let gone = wire::BlockRef {
        host: convert::host(model.host()),
        block: convert::block(key),
    };
    let block = model.block(key);
    block.map_or(gone, |block| reference(block, model))
}

/// Every record a refusal's text names.
fn named(why: &Refusal) -> Vec<Record> {
    use phux_core::block::LayoutError as L;
    let blocks: &[BlockKey] = match why {
        Refusal::Unauthorized { on, bound_to, .. } => {
            let bound_to = bound_to.map(Record::Block);
            return std::iter::once(on.clone()).chain(bound_to).collect();
        }
        Refusal::NotFound(on)
        | Refusal::ChangedSince(on)
        | Refusal::TooNew { record: on, .. }
        | Refusal::Unwritable { record: on, .. } => return vec![on.clone()],
        Refusal::Breaks(broken) => {
            let other = in_rule(&broken.rule);
            return std::iter::once(broken.record.clone())
                .chain(other)
                .collect();
        }
        Refusal::TabLocked(tab) | Refusal::NothingToLock(tab) => return vec![Record::Tab(*tab)],
        Refusal::NameTaken(session) => return vec![Record::Session(*session)],
        Refusal::HeldElsewhere { block, .. }
        | Refusal::StillRunning(block)
        | Refusal::Uncertain(block)
        | Refusal::OnlyOnce(block)
        | Refusal::ClosedHere { block, .. }
        | Refusal::AlreadyHere(block)
        | Refusal::IdTaken(block)
        | Refusal::CloseOwed(block)
        | Refusal::NoPlace(block)
        | Refusal::Layout(L::NotHere(block) | L::AlreadyHere(block)) => &[*block],
        Refusal::Bound { block, to } | Refusal::Layout(L::NoDivider(block, to)) => &[*block, *to],
        Refusal::NotTheOwner
        | Refusal::Conflict { .. }
        | Refusal::Stale { .. }
        | Refusal::Reused
        | Refusal::Closing(_)
        | Refusal::Intake
        | Refusal::NameReserved(_)
        | Refusal::CreatorAway(_)
        | Refusal::Layout(L::TooDeep | L::Stack(_))
        | Refusal::NothingToUndo
        | Refusal::TooEarly(_)
        | Refusal::Invalid(_) => &[],
    };
    blocks.iter().copied().map(Record::Block).collect()
}

/// The other record a broken rule's text names.
const fn in_rule(rule: &Rule) -> Option<Record> {
    Some(match rule {
        Rule::IntakeMissing(key) | Rule::NameTaken(key) | Rule::NoSession(key) => {
            Record::Session(*key)
        }
        Rule::OrdersOtherTab(key)
        | Rule::OrdersTabTwice(key)
        | Rule::PlacedTwice(key)
        | Rule::PlacedAndDetached(key)
        | Rule::NotPlaceable(key) => Record::Tab(*key),
        Rule::HoldsMissing(key)
        | Rule::HoldsForeign(key)
        | Rule::ShownNowhere(key)
        | Rule::AliasTaken(key)
        | Rule::BoundToMissing(key)
        | Rule::BoundToUnfit(key)
        | Rule::BoundApart(key)
        | Rule::ExternalTaken(key)
        | Rule::ExternalElsewhere(key)
        | Rule::ExternalNotClosed(key) => Record::Block(*key),
        _ => return None,
    })
}

/// A refusal for a program. A word never changes once a server has said it.
const fn word(why: &Refusal) -> (ErrorCode, &'static str) {
    use ErrorCode as C;
    match why {
        Refusal::Unauthorized { .. } => (C::PermissionDenied, "not_allowed"),
        Refusal::NotTheOwner => (C::PermissionDenied, "not_the_owner"),
        Refusal::HeldElsewhere { .. } => (C::PreconditionFailed, "held_elsewhere"),
        Refusal::NotFound(_) => (C::NotFound, "not_found"),
        Refusal::Conflict { .. } => (C::PreconditionFailed, "changed"),
        Refusal::Stale { .. } => (C::PreconditionFailed, "not_the_current_run"),
        Refusal::Reused => (C::PreconditionFailed, "operation_reused"),
        Refusal::Closing(_) => (C::PreconditionFailed, "closing"),
        Refusal::TabLocked(_) => (C::PreconditionFailed, "tab_locked"),
        Refusal::Intake => (C::PreconditionFailed, "intake_stays"),
        Refusal::NameTaken(_) => (C::PreconditionFailed, "name_taken"),
        Refusal::NameReserved(_) => (C::InvalidCommand, "name_reserved"),
        Refusal::StillRunning(_) => (C::PreconditionFailed, "still_running"),
        Refusal::Uncertain(_) => (C::PreconditionFailed, "may_be_running"),
        Refusal::OnlyOnce(_) => (C::PreconditionFailed, "runs_only_once"),
        Refusal::CreatorAway(_) => (C::Unavailable, "creator_away"),
        Refusal::ClosedHere { .. } => (C::PreconditionFailed, "closed_here"),
        Refusal::AlreadyHere(_) => (C::PreconditionFailed, "already_here"),
        Refusal::IdTaken(_) => (C::PreconditionFailed, "id_taken"),
        Refusal::NothingToLock(_) => (C::PreconditionFailed, "nothing_to_lock"),
        Refusal::CloseOwed(_) => (C::PreconditionFailed, "close_owed"),
        Refusal::Bound { .. } => (C::PreconditionFailed, "bound"),
        Refusal::NoPlace(_) => (C::PreconditionFailed, "no_place"),
        Refusal::Layout(_) => (C::InvalidCommand, "layout"),
        Refusal::TooNew { .. } => (C::Unsupported, "too_new"),
        Refusal::ChangedSince(_) => (C::PreconditionFailed, "changed_since"),
        Refusal::NothingToUndo => (C::PreconditionFailed, "nothing_to_undo"),
        Refusal::TooEarly(_) => (C::PreconditionFailed, "too_early"),
        Refusal::Breaks(_) => (C::PreconditionFailed, "breaks_a_rule"),
        Refusal::Unwritable { .. } => (C::RecordInvalid, "too_large"),
        Refusal::Invalid(_) => (C::InvalidCommand, "invalid"),
    }
}
