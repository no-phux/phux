//! OpenCode's own session timeline in an agent pane: `session-view` from
//! OpenCode's desktop workspace, drawn on phux's palette.
//!
//! Desktop and phone, and only in a build with the `opencode-view` feature
//! while `[labs] opencode-timeline` is on. An `AgentSession` whose provider is
//! `opencode` and that names its native session is then a place the window
//! can go, and its pane draws the timeline read-only. Everywhere else the
//! calls below answer as if the feature did not exist, so the window
//! behaves exactly as it does without it.
//!
//! Each shown pane asks its phux server where the session's OpenCode
//! server is and connects to it, through a forward when the server is
//! another machine (`live`); a pane that can't says why (`why`). The pane
//! in front, when it holds that endpoint, also writes: session-view's
//! composer, with its agent and model pickers and files, and its
//! permission and question docks (`compose`).
//!
//! The phone form follows only its selected conversation. Its focused
//! composer uses the same OpenCode endpoint as the desktop.

use phux_client_runtime::control::AgentSessionDescriptor;
use phux_protocol::ids::ResourceId;
use rune::{Cx, El, KeyEvent, Tx, Waker};

use crate::desk::Desk;
use crate::ui::tokens::Tokens;

/// The provider slug an OpenCode agent session declares.
const PROVIDER: &str = "opencode";

/// Native titles belong to this connection's cache. A host-supplied alias
/// still wins; only an unnamed resource asks for this fallback.
#[cfg(feature = "opencode-view")]
pub(crate) fn agent_title<'a>(desk: &'a Desk, native: &str) -> Option<&'a str> {
    desk.features
        .opencode
        .titles
        .get(native)
        .filter(|title| !title.trim().is_empty())
        .map(String::as_str)
}

#[cfg(not(feature = "opencode-view"))]
pub(crate) const fn agent_title<'a>(_desk: &'a Desk, _native: &str) -> Option<&'a str> {
    None
}

/// OpenCode's own id for `agent`, when it is an OpenCode session that
/// declares one.
pub(crate) fn native_id(agent: &AgentSessionDescriptor) -> Option<&str> {
    (agent.provider.as_deref() == Some(PROVIDER))
        .then_some(agent.native_id.as_deref())
        .flatten()
        .filter(|id| !id.trim().is_empty())
}

#[cfg(feature = "opencode-view")]
mod auto;
#[cfg(feature = "opencode-view")]
mod compose;
#[cfg(feature = "opencode-view")]
mod entry;
#[cfg(feature = "opencode-view")]
mod host;
#[cfg(feature = "opencode-view")]
mod launch;
#[cfg(feature = "opencode-view")]
mod lifecycle;
#[cfg(feature = "opencode-view")]
mod live;
#[cfg(feature = "opencode-view")]
mod native_fields;
#[cfg(feature = "opencode-view")]
mod state;
#[cfg(feature = "opencode-view")]
mod theme;
#[cfg(feature = "opencode-view")]
mod view;
#[cfg(feature = "opencode-view")]
mod why;

#[cfg(feature = "opencode-view")]
pub(crate) use launch::{
    action as launch_action, command_result, items as launch_items, palette_run as launch_run,
    starter,
};
#[cfg(feature = "opencode-view")]
pub(crate) use lifecycle::{before_poll, shutdown};
#[cfg(feature = "opencode-view")]
pub(crate) use native_fields::NativeField;
#[cfg(feature = "opencode-view")]
pub(crate) use state::{OpenCode, set_display_hz};
#[cfg(feature = "opencode-view")]
pub(crate) use view::{
    key, listen, on_rest, overlays, owns_keys, pane, poll, shows, sync_view_env,
};

#[cfg(not(feature = "opencode-view"))]
mod off;
#[cfg(not(feature = "opencode-view"))]
pub(crate) use off::{
    NativeField, OpenCode, before_poll, command_result, key, launch_action, launch_items,
    launch_run, listen, on_rest, overlays, owns_keys, pane, poll, set_display_hz, shows, shutdown,
    sync_view_env,
};

/// Both shells draw their own creation controls. A pending launch stays
/// visible but cannot be pressed again.
pub(crate) struct Starter {
    pub key: &'static str,
    pub title: &'static str,
    pub label: &'static str,
    pub enabled: bool,
    pub start: fn(&mut Desk),
}

#[cfg(not(feature = "opencode-view"))]
pub(crate) const fn starter(_desk: &Desk) -> Option<Starter> {
    None
}

/// The timeline's seams: its pane and overlays, the keyboard while its
/// composer or a dock has it, and following its sessions each poll.
pub(crate) struct Hooks;

impl crate::features::Feature for Hooks {
    fn session_action(&self, desk: &Desk, t: &Tokens) -> Option<El> {
        #[cfg(feature = "opencode-view")]
        let entry = entry::action(desk, t);
        #[cfg(not(feature = "opencode-view"))]
        let entry: Option<El> = None;
        let launch = launch_action(desk, t);
        match (entry, launch) {
            (None, None) => None,
            (Some(only), None) | (None, Some(only)) => Some(only),
            (Some(first), Some(second)) => Some(
                rune::col()
                    .key("opencode-session-actions")
                    .w_full()
                    .gap(t.space.s2)
                    .child(first)
                    .child(second),
            ),
        }
    }

    fn command_result(
        &self,
        desk: &mut Desk,
        client: &phux_client_runtime::Client,
        request_id: u32,
        result: &phux_protocol::wire::frame::CommandResult,
    ) -> bool {
        command_result(desk, client, request_id, result)
    }

    fn palette(&self, desk: &Desk) -> Vec<crate::palette::Item> {
        launch_items(desk)
    }

    fn palette_run(&self, desk: &mut Desk, id: &str, tx: &mut Tx) -> bool {
        launch_run(desk, id, tx)
    }

    fn before_poll(&self, desk: &mut Desk) -> bool {
        before_poll(desk)
    }

    fn shutdown(&self, desk: &mut Desk) {
        shutdown(desk);
    }

    fn listen(&self, desk: &mut Desk, waker: &Waker) {
        listen(desk, waker);
    }

    fn poll(&self, desk: &mut Desk, clock: f64, tx: &mut Tx) -> bool {
        poll(desk, clock, tx)
    }

    fn lists(&self, agent: &AgentSessionDescriptor) -> bool {
        native_id(agent).is_some()
    }

    fn draws(&self, desk: &Desk, id: &ResourceId) -> Option<&'static str> {
        shows(desk, id).then_some("OpenCode timeline")
    }

    #[cfg(feature = "opencode-view")]
    fn titlebar(&self, desk: &Desk, t: &Tokens) -> Option<El> {
        entry::switch(desk, t)
    }

    #[cfg(feature = "opencode-view")]
    fn pane_control(&self, desk: &Desk, id: &ResourceId, t: &Tokens) -> Option<El> {
        entry::local(desk, id, t)
    }

    fn pane(&self, desk: &Desk, id: &ResourceId, t: &Tokens) -> Option<El> {
        pane(desk, id, t)
    }

    fn overlays(&self, desk: &Desk, t: &Tokens, cx: &mut Cx<Desk>) {
        overlays(desk, t, cx);
    }

    fn display_hz(&self, hz: f64) {
        set_display_hz(hz);
    }

    fn sync_view_env(&self, desk: &Desk, reduced_motion: bool, cx: &Cx<Desk>) {
        sync_view_env(desk, reduced_motion, cx);
    }

    fn on_rest(&self, desk: &mut Desk) -> bool {
        on_rest(desk)
    }

    fn owns_keys(&self, desk: &Desk) -> bool {
        owns_keys(desk)
    }

    #[cfg(feature = "opencode-view")]
    fn inline_phone_keyboard_controls(&self, desk: &Desk) -> bool {
        compose::inline_phone_controls(desk)
    }

    fn key(&self, desk: &mut Desk, event: &KeyEvent, tx: &mut Tx) -> bool {
        key(desk, event, tx)
    }

    #[cfg(feature = "opencode-view")]
    fn native_field_resolve(
        &self,
        desk: &Desk,
        key: &str,
        connection: &str,
    ) -> Option<crate::features::NativeFieldOwner> {
        native_fields::resolve(desk, key, connection)
            .map(crate::features::NativeFieldOwner::OpenCode)
    }

    #[cfg(feature = "opencode-view")]
    fn native_field_active(
        &self,
        desk: &Desk,
        connection: &str,
    ) -> Option<crate::features::NativeFieldOwner> {
        native_fields::active(desk, connection).map(crate::features::NativeFieldOwner::OpenCode)
    }

    #[cfg(feature = "opencode-view")]
    fn native_field_focused(&self, desk: &Desk) -> bool {
        native_fields::focused(desk)
    }

    #[cfg(feature = "opencode-view")]
    fn admit_phone_navigation(&self, desk: &mut Desk) -> bool {
        if !native_fields::prompt_navigation_allowed(desk) {
            return false;
        }
        native_fields::cancel_prompt_composition(desk);
        true
    }

    #[cfg(feature = "opencode-view")]
    fn native_field_identity(&self, owner: &crate::features::NativeFieldOwner) -> String {
        let crate::features::NativeFieldOwner::OpenCode(field) = owner;
        field.identity()
    }

    #[cfg(feature = "opencode-view")]
    fn native_field_label(
        &self,
        owner: &crate::features::NativeFieldOwner,
    ) -> Option<&'static str> {
        let crate::features::NativeFieldOwner::OpenCode(field) = owner;
        Some(field.label())
    }

    #[cfg(feature = "opencode-view")]
    fn native_field_multiline(&self, owner: &crate::features::NativeFieldOwner) -> bool {
        let crate::features::NativeFieldOwner::OpenCode(field) = owner;
        field.multiline()
    }

    #[cfg(feature = "opencode-view")]
    fn native_field_edit<'a>(
        &self,
        desk: &'a Desk,
        owner: &crate::features::NativeFieldOwner,
    ) -> Option<&'a rune::TextEdit> {
        let crate::features::NativeFieldOwner::OpenCode(field) = owner;
        native_fields::edit(desk, field)
    }

    #[cfg(feature = "opencode-view")]
    fn native_field_edit_mut<'a>(
        &self,
        desk: &'a mut Desk,
        owner: &crate::features::NativeFieldOwner,
    ) -> Option<&'a mut rune::TextEdit> {
        let crate::features::NativeFieldOwner::OpenCode(field) = owner;
        native_fields::edit_mut(desk, field)
    }

    #[cfg(feature = "opencode-view")]
    fn native_field_cancel_composition(
        &self,
        desk: &mut Desk,
        owner: &crate::features::NativeFieldOwner,
    ) {
        let crate::features::NativeFieldOwner::OpenCode(field) = owner;
        native_fields::cancel_composition(desk, field);
    }

    #[cfg(feature = "opencode-view")]
    fn native_field_changed(
        &self,
        desk: &mut Desk,
        owner: &crate::features::NativeFieldOwner,
        tx: &mut Tx,
    ) {
        let crate::features::NativeFieldOwner::OpenCode(field) = owner;
        native_fields::changed(desk, field, tx);
    }

    #[cfg(feature = "opencode-view")]
    fn native_field_key(
        &self,
        desk: &mut Desk,
        owner: &crate::features::NativeFieldOwner,
        event: &KeyEvent,
        tx: &mut Tx,
    ) -> bool {
        let crate::features::NativeFieldOwner::OpenCode(field) = owner;
        native_fields::key(desk, field, event, tx)
    }

    #[cfg(feature = "opencode-view")]
    fn native_field_blur(&self, desk: &mut Desk) {
        native_fields::blur(desk);
    }

    #[cfg(feature = "opencode-view")]
    fn native_field_needs_retire_unmounted(
        &self,
        desk: &Desk,
        mounted: &std::collections::HashSet<String>,
    ) -> bool {
        native_fields::needs_retire_unmounted(desk, mounted)
    }

    #[cfg(feature = "opencode-view")]
    fn native_field_retire_unmounted(
        &self,
        desk: &mut Desk,
        mounted: &std::collections::HashSet<String>,
    ) -> bool {
        native_fields::retire_unmounted(desk, mounted)
    }

    #[cfg(feature = "opencode-view")]
    fn native_field_focus_target(
        &self,
        desk: &Desk,
        mounted: &std::collections::HashSet<String>,
        focused: Option<&str>,
    ) -> Option<&'static str> {
        native_fields::focus_target(desk, mounted, focused)
    }

    #[cfg(feature = "opencode-view")]
    fn acp_question_host(
        &self,
        desk: &Desk,
        shown: &ResourceId,
    ) -> Option<(ResourceId, ResourceId)> {
        compose::acp_showing(desk, shown).map(|terminal| (terminal, shown.clone()))
    }
}

#[cfg(test)]
mod tests;
