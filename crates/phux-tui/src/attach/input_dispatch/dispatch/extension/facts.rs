//! Fresh bounded evidence for only the captured session. Supplied labels and
//! later focus cannot select a server, authority, session, or execution.
use super::{EventEnv, Invocation};
use phux_plugin::wire::{EffectResult, EffectValue, MAX_ITEMS, PaneFact};
use phux_protocol::ids::SessionKey;
use phux_protocol::wire::frame::{
    Command, CommandResult, CommandValue, OrgFilter, OrganizationPage, ResourceRecord,
};

pub(super) struct Facts {
    pub page: OrganizationPage,
    pub session: SessionKey,
}

impl<W: crate::attach::RenderSink> EventEnv<'_, '_, W> {
    pub(super) async fn extension_facts(
        &self,
        invocation: &mut Invocation,
    ) -> Result<Facts, EffectResult> {
        if !self.extension_current(invocation) {
            return Err(stale("invocation retired before admission"));
        }
        let session = self.captured_session(invocation)?;
        self.connect_extension_control(invocation).await?;
        let conn = invocation
            .control
            .as_mut()
            .ok_or_else(|| refused("control connection unavailable"))?;
        let page = read_page(conn, session).await?;
        if !self.extension_current(invocation) {
            return Err(stale("invocation retired during admission"));
        }
        self.validate_extension_page(invocation, &page)?;
        Ok(Facts { page, session })
    }

    fn captured_session(&self, invocation: &Invocation) -> Result<SessionKey, EffectResult> {
        let target = &invocation.context.target;
        if invocation.context.client
            != self
                .ctx
                .own_client_id
                .map(phux_protocol::ids::ClientId::get)
        {
            return Err(stale("invoking client replaced"));
        }
        if target.session_handle
            != self
                .ctx
                .peers
                .focused_session
                .map(phux_protocol::ids::SessionId::get)
        {
            return Err(stale("invoking session replaced"));
        }
        target
            .session
            .as_deref()
            .and_then(|value| value.parse().ok())
            .ok_or_else(|| refused("no captured durable session"))
    }

    async fn connect_extension_control(
        &self,
        invocation: &mut Invocation,
    ) -> Result<(), EffectResult> {
        if invocation.control.is_none() {
            let dial = self
                .ctx
                .control_dial
                .ok_or_else(|| refused("no captured control route"))?;
            let mut conn = crate::attach::connection::Connection::connect_dial(dial)
                .await
                .map_err(|e| refused(e.to_string()))?;
            conn.set_reply_deadline(Some(std::time::Duration::from_secs(3)));
            invocation.control = Some(conn);
        }
        let conn = invocation
            .control
            .as_ref()
            .ok_or_else(|| refused("control connection unavailable"))?;
        if conn.server_id() != Some(invocation.server.as_slice()) {
            return Err(stale("control route reached a replacement server"));
        }
        Ok(())
    }

    fn validate_extension_page(
        &self,
        invocation: &Invocation,
        page: &OrganizationPage,
    ) -> Result<(), EffectResult> {
        let target = &invocation.context.target;
        if target.authority.as_deref() != Some(page.authority.to_string().as_str()) {
            return Err(stale("authority replaced or unobserved"));
        }
        let arrangement = page
            .sessions
            .iter()
            .find(|session| target.session.as_deref() == Some(session.key.to_string().as_str()))
            .and_then(|session| session.arrangement)
            .map(|key| key.to_string());
        if target.arrangement != arrangement {
            return Err(stale("captured arrangement replaced"));
        }
        let Some(anchor) = invocation.anchor.as_ref() else {
            return Ok(());
        };
        let record = page
            .resources
            .iter()
            .find(|record| record.live.as_ref() == Some(anchor))
            .ok_or_else(|| stale("captured execution no longer belongs to this session"))?;
        if !matches_target(record, target) {
            return Err(stale("captured resource activation or instance replaced"));
        }
        if !self.extension_anchor_visible(invocation) {
            return Err(stale("captured pane presentation was removed or replaced"));
        }
        Ok(())
    }

    pub(super) fn extension_anchor_window(&self, invocation: &Invocation) -> Option<usize> {
        let group = invocation.anchor_group?;
        let anchor = invocation.anchor.as_ref()?;
        let index = self
            .ctx
            .workspace
            .groups
            .iter()
            .position(|candidate| candidate.id == group)?;
        let tree = self.ctx.workspace.groups[index].state.tree.as_ref()?;
        crate::layout::leaves(tree)
            .contains(anchor)
            .then_some(index)
    }

    pub(super) fn extension_anchor_visible(&self, invocation: &Invocation) -> bool {
        let Some(anchor) = invocation.anchor.as_ref() else {
            return true;
        };
        if invocation.anchor_group.is_some() {
            return self.extension_anchor_window(invocation).is_some();
        }
        crate::attach::floating::floating_pane(self.panes) == Some(anchor)
    }

    pub(super) fn extension_visible(&self, pane: &phux_protocol::ResourceId) -> bool {
        if crate::attach::floating::floating_pane(self.panes) == Some(pane) {
            return true;
        }
        self.ctx.workspace.groups.iter().any(|group| {
            group
                .state
                .tree
                .as_ref()
                .is_some_and(|tree| crate::layout::leaves(tree).contains(pane))
        })
    }

    pub(super) fn pane_facts(&self, invocation: &Invocation, facts: &Facts) -> EffectValue {
        let mut panes: Vec<_> = facts
            .page
            .resources
            .iter()
            .filter_map(|record| self.pane_fact(invocation, record))
            .take(MAX_ITEMS)
            .collect();
        panes.sort_by(|a, b| a.pane.cmp(&b.pane));
        let captured = panes
            .iter()
            .find(|pane| Some(&pane.pane) == invocation.context.target.resource_handle.as_ref())
            .cloned()
            .map(Box::new);
        let captured_bytes = serde_json::to_vec(&captured).map_or(0, |value| value.len());
        let mut remaining =
            phux_plugin::wire::MAX_FRAME_BYTES.saturating_sub(captured_bytes + 4096);
        panes.retain(|pane| {
            let bytes = serde_json::to_vec(pane).map_or(usize::MAX, |value| value.len());
            if bytes > remaining {
                return false;
            }
            remaining = remaining.saturating_sub(bytes + 1);
            true
        });
        EffectValue::Panes { panes, captured }
    }

    fn pane_fact(&self, invocation: &Invocation, record: &ResourceRecord) -> Option<PaneFact> {
        let id = record.live.as_ref()?;
        if !self.extension_visible(id) {
            return None;
        }
        let slot = self.panes.get(id);
        let agent = self.ctx.agent_meta.get(id);
        let mut target = invocation.context.target.clone();
        target.resource = Some(record.key.to_string());
        target.resource_handle = Some(id.to_string());
        target.activation = record.activation.map(|activation| activation.id.get());
        target.instance = record
            .activation
            .map(|activation| phux_protocol::ids::hex16(activation.instance.as_bytes()));
        target.group = None;
        target.entry = None;
        Some(PaneFact {
            pane: id.to_string(),
            target,
            title: slot.map_or_else(String::new, |slot| bounded(&slot.last_title, 256)),
            cwd: slot
                .and_then(|slot| slot.cwd.as_ref())
                .map(|cwd| bounded(cwd, 1024)),
            agent: agent
                .and_then(|agent| agent.kind.as_ref())
                .map(|kind| bounded(kind, 64)),
            state: agent.map(|agent| format!("{:?}", agent.state).to_lowercase()),
        })
    }
}

async fn read_page(
    conn: &mut crate::attach::connection::Connection,
    session: SessionKey,
) -> Result<OrganizationPage, EffectResult> {
    let reply = conn
        .request(
            1,
            Command::GetOrganization {
                filter: OrgFilter::Session(session),
                page_size: 256,
                cursor: None,
            },
        )
        .await
        .map_err(|e| refused(e.to_string()))?;
    let (answer, _) = reply.into_parts();
    let CommandResult::OkWith(CommandValue::OrganizationPage(page)) = answer else {
        return Err(refused("captured session inventory refused"));
    };
    if page.next_cursor.is_some() || page.resources.len() > MAX_ITEMS {
        return Err(refused("captured session exceeds bounded pane inventory"));
    }
    Ok(*page)
}
fn bounded(value: &str, count: usize) -> String {
    value.chars().take(count).collect()
}
fn matches_target(record: &ResourceRecord, target: &phux_plugin::ActionTarget) -> bool {
    let Some(activation) = record.activation else {
        return false;
    };
    target.resource.as_deref() == Some(record.key.to_string().as_str())
        && target.activation == Some(activation.id.get())
        && target.instance.as_deref()
            == Some(phux_protocol::ids::hex16(activation.instance.as_bytes()).as_str())
}
fn stale(reason: impl Into<String>) -> EffectResult {
    EffectResult::Stale {
        reason: reason.into(),
    }
}
fn refused(reason: impl Into<String>) -> EffectResult {
    super::refused(reason)
}
