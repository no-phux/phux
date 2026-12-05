//! Original-target paste through existing untrusted input admission and receipts.
//! Never broadcast with synchronized input or infer a newer focus.
use super::{EffectResult, EventEnv, Invocation, Pending, refused};
use phux_client_core::input_replay::{UserPasteDelivery, operation_id_hex, user_paste_delivery};
use phux_protocol::{
    ResourceId,
    input::{
        InputEvent,
        paste::{PasteEvent, PasteTrust},
    },
};

impl<W: crate::attach::RenderSink> EventEnv<'_, '_, W> {
    pub(super) async fn poll_extension_paste_receipt(
        &self,
        invocation: &mut Invocation,
    ) -> Result<(bool, bool), super::AttachError> {
        let Some(Pending::Paste { id, result, .. }) = invocation.pending.as_mut() else {
            return Ok((true, false));
        };
        let Some(result) = result.take() else {
            return Ok((true, false));
        };
        let id = *id;
        invocation.pending = None;
        match self.extension_facts(invocation).await {
            Ok(_) => {
                invocation.reply(id, result);
                Ok((true, true))
            }
            Err(stale) => {
                invocation.reply(id, stale);
                Ok((false, true))
            }
        }
    }

    pub(super) async fn extension_paste(
        &mut self,
        invocation: &mut Invocation,
        id: u64,
        text: &str,
    ) -> Result<(bool, bool), super::AttachError> {
        let result = self.submit_extension_paste(invocation, id, text).await;
        if let Some(result) = result {
            invocation.reply(id, result);
        }
        Ok((true, true))
    }

    async fn submit_extension_paste(
        &mut self,
        invocation: &mut Invocation,
        id: u64,
        text: &str,
    ) -> Option<EffectResult> {
        let target = match self.captured_paste_target(invocation) {
            Ok(target) => target,
            Err(result) => return Some(result),
        };
        if let Err(result) = self.admit_paste_text(&target, text) {
            return Some(result);
        }
        let delivery = self.extension_paste_delivery(&target, text);
        let event = InputEvent::Paste(PasteEvent {
            data: text.as_bytes().to_vec(),
            trust: PasteTrust::Untrusted,
        });
        match delivery {
            UserPasteDelivery::Refused(reason) => Some(refused(reason)),
            UserPasteDelivery::Raw => {
                let sent = self.conn.send(&event.into_frame(target)).await;
                Some(EffectResult::UnknownDelivery { reason: sent.err().map_or_else(|| "raw untrusted paste sent once without a delivery receipt; do not retry blindly".into(), |error| error.to_string()) })
            }
            UserPasteDelivery::Acknowledged => {
                self.queue_extension_paste(invocation, id, target, event)
                    .await
            }
        }
    }

    fn captured_paste_target(&self, invocation: &Invocation) -> Result<ResourceId, EffectResult> {
        let target = invocation
            .anchor
            .as_ref()
            .ok_or_else(|| refused("no captured execution"))?;
        let slot = self
            .panes
            .get(target)
            .ok_or_else(|| refused("captured pane no longer exists"))?;
        self.admit_paste_lease(slot, invocation)?;
        if slot.exited.is_some() || slot.satellite_down {
            return Err(refused("captured execution is not running"));
        }
        if !self.conn.can_route_terminal(target) || self.ctx.is_surface_leaf(target) {
            return Err(refused("captured execution is not input-ready"));
        }
        Ok(target.clone())
    }

    fn admit_paste_lease(
        &self,
        slot: &crate::attach::pane_state::PaneSlot,
        invocation: &Invocation,
    ) -> Result<(), EffectResult> {
        if slot.input_holder != invocation.holder {
            return Err(refused("captured input lease changed"));
        }
        if slot
            .input_holder
            .is_some_and(|holder| Some(holder) != self.ctx.own_client_id)
        {
            return Err(refused("another client holds the input lease"));
        }
        Ok(())
    }

    fn admit_paste_text(&self, target: &ResourceId, text: &str) -> Result<(), EffectResult> {
        let bracketed =
            crate::attach::pane_state::published_terminal(self.ctx.engine_kernel, target)
                .and_then(|terminal| {
                    terminal
                        .mode(libghostty_vt::mode::Mode::BRACKETED_PASTE)
                        .ok()
                })
                .unwrap_or(false);
        if crate::attach::paste_safety::needs_confirmation(text.as_bytes(), bracketed) {
            return Err(refused(
                "unsafe paste needs explicit user confirmation; no input delivered",
            ));
        }
        Ok(())
    }

    fn extension_paste_delivery(&self, target: &ResourceId, text: &str) -> UserPasteDelivery {
        let journal = self.ctx.input_replay;
        let fenced = journal.is_some_and(|journal| journal.borrow().delivery_fenced(target));
        if fenced {
            return UserPasteDelivery::Refused(
                "delivery is fenced; inspect captured execution before resending",
            );
        }
        let acknowledged =
            target.is_local() && journal.is_some_and(|journal| journal.borrow().active());
        let ordered = journal.is_some_and(|journal| journal.borrow().must_order_after(target));
        user_paste_delivery(text.as_bytes(), acknowledged, ordered, fenced)
    }

    async fn queue_extension_paste(
        &mut self,
        invocation: &mut Invocation,
        id: u64,
        target: ResourceId,
        event: InputEvent,
    ) -> Option<EffectResult> {
        let Some(journal) = self.ctx.input_replay else {
            return Some(refused("input journal unavailable"));
        };
        let operation = crate::attach::input_replay::mint_input_operation_id();
        let frames = {
            let mut state = journal.borrow_mut();
            if let Err(report) = state.submit(operation, target, vec![event]) {
                return Some(refused(report.message));
            }
            let (reports, frames) = state.next_frames(&mut *self.ctx.next_request_id);
            state.defer_reports(reports);
            frames
        };
        invocation.pending = Some(Pending::Paste {
            id,
            operation: operation_id_hex(&operation),
            result: None,
        });
        if let Err(error) = super::super::send_replay_frames(self.conn, journal, &frames).await {
            invocation.pending = None;
            return Some(EffectResult::UnknownDelivery {
                reason: error.to_string(),
            });
        }
        None
    }
}
