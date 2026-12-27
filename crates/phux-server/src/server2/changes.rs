//! A change that a client asks for: carried out, or only worked out.

use std::cell::{Cell, OnceCell};

use phux_core::OperationId;
use phux_core::Stamp;
use phux_core::block::{Command, Op, Opaque};
use phux_protocol::v2::client::Apply as ApplyAsked;
use phux_protocol::v2::server::AppliedOk;
use phux_protocol::wire::frame::ErrorCode;

use super::again::Again;
use super::asks::{Answer, not_found};
use super::audited::Deed;
use super::host::Server;
use super::keep::Stored;
use super::listeners::Others;
use super::rest::Rest;
use super::rights::{On, not_approved, verb};
use crate::creators::{Apply, Opening, Registry, Starts};
use crate::edge2::{Asked, No, applied};

/// [`Registry::apply_for`] or [`Registry::would`].
pub(super) type Change = fn(&mut Registry<Stored, Rest>, Apply<'_>, Stamp) -> Result<Asked, No>;

impl Server {
    pub(super) fn apply(&mut self, client: u32, ask: ApplyAsked, now: Stamp) -> Answer {
        let operation = OperationId::from_bytes(*ask.operation.as_bytes());
        // One sent before gets its first answer.
        let is_new = self.registry.model().receipt(operation).is_none();
        if is_new {
            if let Some(again) = Again::of(&ask) {
                return self.run_again(client, ask, again, now);
            }
            self.may_bring(client, &ask)?;
        }
        self.apply_with(client, ask, None, now)
    }

    /// Carry it out. `runs` is what a block that is started again runs, if its
    /// creator was asked.
    pub(super) fn apply_with(
        &mut self,
        client: u32,
        ask: ApplyAsked,
        runs: Option<Opaque>,
        now: Stamp,
    ) -> Answer {
        let request_id = ask.request_id;
        let apply: Change = Registry::apply_for;
        let asked = self.change(client, (ask, runs), now, apply)?;
        self.record(
            client,
            Deed::applied(&asked.command.op, &asked.applied.transition),
        );
        let Some(one) = self.clients.get(&client) else {
            return Ok(());
        };
        let answer = applied(&asked.applied, self.registry.model(), &one.viewer())?;
        one.out.say(AppliedOk {
            request_id,
            applied: Box::new(answer),
        });
        Ok(())
    }

    /// Ask the registry for a change as this client: to carry it out, or only
    /// what it would do.
    pub(super) fn change(
        &mut self,
        client: u32,
        (mut ask, runs): (ApplyAsked, Option<Opaque>),
        now: Stamp,
        what: Change,
    ) -> Result<Asked, No> {
        let gone = || not_found("that client");
        let one = self.clients.get(&client).ok_or_else(gone)?;
        let mut settings = self.settings.now();
        settings.first.always = self.always(one);
        settings.choose(&mut ask);
        let operation = OperationId::from_bytes(*ask.operation.as_bytes());
        if self.claimed.contains(&operation) {
            return Err(No::used());
        }
        let caller = one.caller.clone();
        // One that core can't read is refused below, in better words.
        let op: Option<Op> = serde_json::to_value(&*ask.op)
            .and_then(serde_json::from_value)
            .ok();
        if let Some(op) = op {
            let command = Command { operation, op };
            let model = self.registry.model();
            let busy = self.young.admit(model, &command, &caller, now);
            busy.map_err(|busy| {
                let mut no = No::new(ErrorCode::ResourceExhausted, "busy", busy.to_string());
                let left = busy.until.as_millis().saturating_sub(now.as_millis());
                no.refusal.again_in_ms = Some(u32::try_from(left).unwrap_or(u32::MAX));
                no
            })?;
        }
        let viewer = one.viewer();
        let held = Cell::new(false);
        let records = self.registry.around().records.clone();
        let others = Others {
            here: &self.clients,
            records: records.as_deref(),
            known: &self.known,
            paired: OnceCell::new(),
        };
        let asked = Apply {
            operation: ask.operation,
            op: &ask.op,
            options: ask.options.unwrap_or_default(),
            runs,
            caller: &caller,
            viewer: &viewer,
            may: &|asks, record| {
                let may = one.rights.on_record(&self.known, record);
                held.set(held.get() || may.is_held(verb(asks)));
                may.has(verb(asks))
            },
            may_go: &|was, now| others.may_go(&one.rights, was, now),
            may_open: &|need, starts| {
                let on = match starts {
                    Starts::New(block) => On::New(block),
                    Starts::Again(block) => On::Block(block),
                };
                one.rights.check(need, on, "open that")
            },
            opening: Opening::default(),
        };
        what(&mut self.registry, asked, now).map_err(|no| {
            let lacks = no.refusal.reason == "not_allowed";
            if lacks && held.get() {
                not_approved("do that")
            } else {
                no
            }
        })
    }
}
