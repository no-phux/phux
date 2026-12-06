//! Preserve before submission; poll the retained native task without stalling attach input.
use super::facts::Facts;
use super::*;
use crate::attach::plugin_session::{courier::Courier, creation::PendingCreate};
use phux_protocol::wire::frame::{Committed, LaunchSpec};

impl<W: crate::attach::RenderSink> EventEnv<'_, '_, W> {
    fn capture_courier(
        &self,
        invocation: &mut Invocation,
        facts: &Facts,
    ) -> Result<Courier, EffectResult> {
        if let Some(courier) = &invocation.courier {
            return Ok(courier.clone());
        }
        let Some(crate::attach::Dial::Uds(socket)) = self.ctx.control_dial else {
            return Err(refused("no captured local courier route"));
        };
        let socket = if socket.is_absolute() {
            socket.clone()
        } else {
            std::env::current_dir()
                .map_err(|error| refused(error.to_string()))?
                .join(socket)
        };
        let lease = invocation
            .session
            .invocation_lease()
            .ok_or_else(|| refused("invocation endpoint retired"))?;
        let courier = Courier::new(
            lease,
            socket,
            invocation.server.clone(),
            facts.page.authority,
            facts.session,
            invocation.context.client,
            invocation.context.target.clone(),
        );
        invocation.courier = Some(courier.clone());
        Ok(courier)
    }

    pub(super) async fn begin_extension_resource(
        &self,
        invocation: &mut Invocation,
        facts: &Facts,
        launch: LaunchSpec,
    ) -> Result<(), EffectResult> {
        let courier = self.capture_courier(invocation, facts)?;
        let operation = phux_client::org::mint_operation();
        courier
            .prepare(operation)
            .await
            .map_err(|error| refused(format!("native creation not dispatched: {error}")))?;
        // Filesystem work carries data, not permission to resume this caller.
        if let Err(result) = self.extension_facts(invocation).await {
            let _ = courier.no_creation(operation).await;
            return Err(result);
        }
        let Some(conn) = invocation.control.take() else {
            let _ = courier.no_creation(operation).await;
            return Err(refused("captured control connection retired"));
        };
        invocation.pending_create = Some(PendingCreate::start(
            conn,
            operation,
            facts.session,
            launch,
            courier,
        ));
        Ok(())
    }

    pub(super) async fn admit_created_open(
        &self,
        invocation: &mut Invocation,
        pane: &crate::attach::plugin_session::OwnedPane,
        placement: phux_config::plugin::PluginPanePlacement,
    ) -> Result<usize, EffectResult> {
        let facts = self.extension_facts(invocation).await?;
        let current = facts
            .page
            .resources
            .iter()
            .find(|record| Some(record.key) == pane.resource)
            .and_then(phux_client::org::live_target);
        if current.as_ref() != Some(&pane.target) {
            return Err(refused(
                "created execution retired or replaced before presentation",
            ));
        }
        if placement == phux_config::plugin::PluginPanePlacement::Overlay
            && crate::attach::floating::floating_pane(self.panes).is_some()
        {
            return Err(refused(
                "another floating presentation opened while creation was pending",
            ));
        }
        self.extension_anchor_window(invocation)
            .ok_or_else(|| refused("original anchor group retired"))
    }

    pub(super) async fn poll_extension_creation(
        &mut self,
        invocation: &mut Invocation,
    ) -> Result<(bool, bool), AttachError> {
        if !invocation
            .pending_create
            .as_ref()
            .is_some_and(PendingCreate::ready)
        {
            return Ok((true, false));
        }
        let Some(Pending::Create {
            id,
            anchor,
            title,
            placement,
        }) = invocation.pending.take()
        else {
            return Ok((false, true));
        };
        let result = match take_created(invocation).await {
            Ok((receipt, witness_error)) => {
                self.finish_extension_open(
                    invocation,
                    receipt,
                    witness_error,
                    anchor,
                    &title,
                    placement,
                )
                .await
            }
            Err(result) => result,
        };
        invocation.reply(id, result);
        Ok((true, true))
    }
}
async fn take_created(
    invocation: &mut Invocation,
) -> Result<(Committed, Option<String>), EffectResult> {
    let result = match invocation.pending_create.as_mut() {
        Some(pending) => pending.wait().await,
        None => Err("native creation owner unavailable".into()),
    };
    invocation.pending_create = None;
    let created = result.map_err(|reason| {
        invocation.unknown_creation = true;
        EffectResult::UnknownDelivery { reason }
    })?;
    invocation.control = Some(created.conn);
    match created.result {
        Ok(receipt) => {
            invocation.unknown_creation = created.witness_error.is_some()
                || receipt.target.is_none()
                || receipt.resource.is_none();
            Ok((receipt, created.witness_error))
        }
        Err(
            error @ (phux_client::org::OrgError::Refused(_)
            | phux_client::org::OrgError::Unsupported),
        ) => Err(refused(error.to_string())),
        Err(error) => {
            invocation.unknown_creation = true;
            Err(EffectResult::UnknownDelivery {
                reason: error.to_string(),
            })
        }
    }
}
