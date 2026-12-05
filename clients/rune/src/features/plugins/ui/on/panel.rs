//! A plugin's panel: one sheet-like surface per plugin, opened only from
//! a gesture (its own palette command, or a press or key on something it
//! drew), so it never takes the keyboard on its own. The window draws the
//! sheet, its title with the plugin's name, its close and its foot; the
//! plugin draws the body, clipped. Escape, the close and the scrim close
//! it, and so does `ctx.ClosePanel()` from any entry.

use std::rc::Rc;

use rune::{El, col, text};
use rune_psychoscript::{HostCtx, Val};

use super::Running;
use super::host::{MAX_PANELS, Panel, Reg, Request, spec};
use crate::desk::Desk;
use crate::ui::tokens::SheetWidth;
use crate::ui::tokens::layout::PLUGIN_UI;
use crate::ui::{Paint, Sheet, Tokens};

/// The running plugin whose panel is open, if any: one at a time, and
/// only while the plugin runs and still adds a panel.
pub(super) fn shown(desk: &Desk) -> Option<&Running> {
    (desk.features.plugin_ui.running.iter())
        .find(|r| r.reg.panel_open.get() && r.stopped().is_none() && r.reg.panel.borrow().is_some())
}

/// Close every plugin's panel.
pub(super) fn close(desk: &mut Desk) {
    for running in &desk.features.plugin_ui.running {
        running.reg.panel_open.set(false);
    }
}

/// Open `plugin`'s panel, closing any other: a gesture asked.
pub(super) fn open(desk: &Desk, plugin: &str) {
    for running in &desk.features.plugin_ui.running {
        running
            .reg
            .panel_open
            .set(running.found.id == plugin && running.reg.panel.borrow().is_some());
    }
}

/// The open panel's sheet.
pub(super) fn sheet(desk: &Desk, t: &Tokens) -> Option<El> {
    let running = shown(desk)?;
    let panel = running.reg.panel.borrow();
    let panel = panel.as_ref()?;
    super::view::ink(running, t);
    let version = super::view::version(running, t);
    let body = running.script.render_fn::<Desk>(
        &format!("panel:{}", panel.id),
        version,
        t.roles.mode == phux_design::Mode::Dark,
        &panel.render,
        &[],
    );
    let id = &running.found.id;
    let body = col()
        .key(format!("plugin-ui-panel-{id}-body"))
        .w_full()
        .max_h(PLUGIN_UI.panel)
        .clip_rounded(0.0)
        .child(body);
    // The plugin's name beside its title, in the window's own ink: the
    // panel is the plugin's, never the window's.
    let from = text(format!("from {}", running.found.name))
        .key("plugin-ui-panel-from")
        .font(t.ty.caption)
        .color(t.roles.text.faint.paint())
        .truncate();
    let sheet = Sheet::new(
        "plugin-ui-panel",
        panel.title.clone(),
        SheetWidth::Compact,
        close,
    )
    .aside(from)
    .hints(vec![("esc", "close")]);
    Some(sheet.build(desk, body, t))
}

/// `ctx.AddPanel({ id, title, render })` (one per plugin),
/// `ctx.OpenPanel()`, only from a gesture, and `ctx.ClosePanel()`.
pub(super) fn bind(ctx: &mut HostCtx<'_>, obj: Val, reg: &Rc<Reg>) {
    let r = reg.clone();
    let add = ctx.new_local_fn("AddPanel", move |ctx, args| {
        let (id, title, render) = spec(ctx, args.get(0), "AddPanel", "render")?;
        let mut panel = r.panel.borrow_mut();
        if panel.is_some() {
            return Err(ctx.error(&format!("a plugin adds at most {MAX_PANELS} panel")));
        }
        *panel = Some(Panel { id, title, render });
        Ok(Val::UNDEFINED)
    });
    ctx.obj_set_str(obj, "AddPanel", add);

    let r = reg.clone();
    let open = ctx.new_local_fn("OpenPanel", move |ctx, _| {
        if r.panel.borrow().is_none() {
            return Err(ctx.error("OpenPanel needs a panel: call ctx.AddPanel first"));
        }
        if !r.gesture.get() {
            return Err(ctx.error("OpenPanel runs only from a press"));
        }
        r.ask(Request::OpenPanel).map_err(|why| ctx.error(why))?;
        Ok(Val::UNDEFINED)
    });
    ctx.obj_set_str(obj, "OpenPanel", open);

    let r = reg.clone();
    let close = ctx.new_local_fn("ClosePanel", move |_, _| {
        r.panel_open.set(false);
        Ok(Val::UNDEFINED)
    });
    ctx.obj_set_str(obj, "ClosePanel", close);
}

/// Escape closes the panel.
pub(super) fn key(desk: &mut Desk, event: &rune::KeyEvent) {
    if matches!(event.key, rune::Key::Escape) {
        close(desk);
    }
}
