//! Plugin handlers: manifest actions run as jobs, manifest panes opened as
//! terminals.

use phux_config::plugin::actions::plugin_action_target;

use crate::attach::actions::{PendingSplit, PendingWindow, SplitHost};
use crate::attach::input_dispatch::args::str_arg;
use crate::attach::input_dispatch::dispatch::{
    predicted_split_size, set_spawn_initial_size, spawn_initial_size,
};
use crate::attach::plugin_actions;
use crate::attach::plugin_panes::HostedPlacement;
use crate::layout::SplitDir;

use super::ActionCall;

/// Hand the effect pass a plugin action run as a background job.
/// The action id is `id` (what a config binding can spell), or the older
/// `action` from callers that build the args directly.
pub(in crate::attach) fn plugin_action(
    ActionCall {
        resolved,
        ctx,
        focused,
        effects,
        panes,
    }: ActionCall<'_, '_>,
) {
    if resolved
        .args
        .get(crate::attach::plugin_catalog::DIAGNOSTICS)
        .and_then(toml::Value::as_bool)
        == Some(true)
    {
        crate::attach::plugin_catalog::show_diagnostics(ctx);
        return;
    }
    let Some((plugin, action_id)) = plugin_action_target(&resolved.args) else {
        tracing::warn!(
            args = ?resolved.args,
            "plugin-action missing/bad `plugin`/`id` args",
        );
        effects.bell = true;
        return;
    };
    // Lua actions run on the Lua thread, which asks this loop for what
    // only a client can do.
    let lua_scope = || {
        let session_id = ctx.peers.focused_session;
        let session = ctx
            .peers
            .sessions
            .iter()
            .find(|s| Some(s.id) == session_id)
            .map(phux_lua::session_id);
        let origin = match ctx.plugin_action_source {
            phux_plugin::ActionSource::TuiPalette => phux_lua::Origin::Palette,
            _ => phux_lua::Origin::Key,
        };
        crate::lua::scope(origin, session, focused)
    };
    if plugin == crate::lua::PLUGIN {
        crate::lua::route_owned(
            Some(ctx.lua_owner),
            plugin,
            action_id,
            &resolved.args,
            lua_scope(),
        );
        return;
    }
    let mut context = plugin_actions::capture_context(ctx, focused);
    if let Some(input) = resolved.args.get("input") {
        let Ok(input) = serde_json::to_value(input) else {
            effects.bell = true;
            return;
        };
        context = context.with_input(input);
    }
    let Some((_, declaration)) = ctx.plugin_catalog.action(plugin, action_id) else {
        effects.bell = true;
        return;
    };
    if declaration.protocol == phux_config::plugin::ActionProtocol::StdioV1 {
        ctx.plugin_sessions.queued = Some(crate::attach::plugin_session::Launch {
            contribution: phux_plugin::catalog::ContributionId::action(plugin, action_id),
            generation: ctx.plugin_catalog.generation,
            cwd: focused
                .and_then(|id| panes.get(id))
                .and_then(|slot| slot.cwd.clone()),
            anchor: focused.cloned(),
            anchor_group: crate::attach::plugin_session::capture_group(ctx.workspace, focused),
            replica: focused
                .and_then(|id| ctx.engine_kernel.published(id))
                .map(|replica| replica.key().clone()),
            holder: focused
                .and_then(|id| panes.get(id))
                .and_then(|slot| slot.input_holder),
            request: phux_plugin::PluginActionRequest {
                plugin_id: plugin.to_owned(),
                action_id: action_id.to_owned(),
                timeout: None,
                cwd: None,
                context,
            },
        });
    } else {
        effects.job = Some(plugin_actions::plugin_job(
            plugin.to_owned(),
            action_id.to_owned(),
            context,
        ));
    }
}

/// Open a plugin `[[panes]]` entry as a Terminal via the ordinary spawn:
/// `split`/`zoomed` park a split, `tab` a window, `overlay` a
/// floating box. An unknown pair (disabled, typo) bells.
pub(in crate::attach) fn plugin_pane(
    ActionCall {
        resolved,
        ctx,
        focused,
        effects,
        ..
    }: ActionCall<'_, '_>,
) {
    if let (Some(plugin), Some(profile), Some(anchor)) = (
        str_arg(resolved, "plugin"),
        str_arg(resolved, "profile"),
        focused,
    ) {
        effects.bell = !crate::attach::plugin_profiles::queue(ctx, &plugin, &profile, anchor);
        return;
    }
    let (Some(plugin), Some(pane)) = (str_arg(resolved, "plugin"), str_arg(resolved, "pane"))
    else {
        tracing::warn!(
            args = ?resolved.args,
            "plugin-pane missing/bad `plugin`/`pane` args",
        );
        effects.bell = true;
        return;
    };
    let Some(entry) = ctx
        .plugin_panes
        .iter()
        .find(|e| e.plugin_id == plugin && e.pane_id == pane)
    else {
        tracing::warn!(
            plugin = %plugin,
            pane = %pane,
            "plugin-pane names no hostable pane (unknown or disabled); dropping",
        );
        effects.bell = true;
        return;
    };
    if ctx
        .control_dial
        .is_some_and(|dial| !matches!(dial, crate::attach::Dial::Uds(_)))
    {
        ctx.overlays
            .push(Box::new(crate::render::overlay::ToastOverlay::new(
                "Plugin pane unavailable",
                vec![
                    "This remote primary has no executable mapping for the local plugin package."
                        .into(),
                ],
                ctx.theme,
            )));
        effects.bell = true;
        return;
    }
    let state = phux_plugin::paths::default_plugin_state_dir(&entry.plugin_id);
    if let Err(error) = phux_plugin::paths::create_state_dir(&state) {
        tracing::warn!(%error, "plugin pane state unavailable");
        effects.bell = true;
        return;
    }
    let request_id = ctx.take_request_id();
    let mut frame = entry.spawn_frame(request_id);
    match entry.placement {
        HostedPlacement::Split | HostedPlacement::Zoomed => {
            let Some(focused_id) = focused.cloned() else {
                tracing::warn!(
                    plugin = %plugin,
                    pane = %pane,
                    "plugin-pane split/zoomed placement needs a focused pane; dropping",
                );
                effects.bell = true;
                return;
            };
            let pending = PendingSplit {
                focused_at_request: focused_id,
                // Side-by-side, matching the palette's
                // `split-pane` default (vertical divider).
                dir: SplitDir::Horizontal,
                zoom_on_spawn: entry.placement == HostedPlacement::Zoomed,
                host: SplitHost::Attached,
                adopt: None,
            };
            set_spawn_initial_size(&mut frame, predicted_split_size(ctx, &pending));
            effects.spawn_terminal = Some((request_id, pending, frame));
        }
        HostedPlacement::Overlay => {
            // Sized to the box interior; no window adopts it.
            set_spawn_initial_size(
                &mut frame,
                spawn_initial_size(ctx, |content| {
                    let inner = crate::attach::floating::floating_box(content).inner;
                    Some((inner.w, inner.h))
                }),
            );
            effects.spawn_floating = Some((request_id, entry.title.clone(), frame));
        }
        HostedPlacement::Tab => {
            set_spawn_initial_size(
                &mut frame,
                spawn_initial_size(ctx, |content| Some((content.w, content.h))),
            );
            effects.spawn_window = Some((
                request_id,
                PendingWindow {
                    name: entry.title.clone(),
                    adopt: None,
                },
                frame,
            ));
        }
    }
}
