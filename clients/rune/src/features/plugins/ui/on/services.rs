//! The services behind capabilities: `Panes` and `Actions`. Each checks
//! its grant on every call, and the ones that act on the window check for
//! a gesture and only ask; the window applies the ask after the entry
//! returns (`host::apply`).

use std::rc::Rc;

use rune_psychoscript::{Data, HostCtx, Val};

use super::host::{PaneFact, Reg, Request};

pub(super) fn panes_service(ctx: &mut HostCtx<'_>, reg: &Rc<Reg>) -> Val {
    let obj = ctx.new_object(2);
    let r = reg.clone();
    let list = ctx.new_local_fn("List", move |ctx, _| {
        if !r.granted("panes.read") {
            return Err(
                ctx.error("Panes.List is not granted: add \"panes.read\" to [ui] capabilities")
            );
        }
        let items = r.panes.borrow().iter().map(PaneFact::data).collect();
        Ok(Data::List(items).to_val(ctx))
    });
    ctx.obj_set_str(obj, "List", list);
    let r = reg.clone();
    let focus = ctx.new_local_fn("Focus", move |ctx, args| {
        if !r.granted("panes.focus") {
            return Err(
                ctx.error("Panes.Focus is not granted: add \"panes.focus\" to [ui] capabilities")
            );
        }
        if !r.gesture.get() {
            return Err(ctx.error("Panes.Focus runs only from a press"));
        }
        let wanted = ctx.as_str(args.get(0)).unwrap_or_default();
        // Only a pane of the selected session the window lists.
        let pane = r
            .panes
            .borrow()
            .iter()
            .find(|p| p.id.to_string() == wanted)
            .cloned();
        let Some(pane) = pane else {
            return Err(ctx.error(&format!("no pane {wanted} in this session")));
        };
        r.ask(Request::Focus(pane.id, pane.session))
            .map_err(|why| ctx.error(why))?;
        Ok(Val::UNDEFINED)
    });
    ctx.obj_set_str(obj, "Focus", focus);
    obj
}

pub(super) fn actions_service(ctx: &mut HostCtx<'_>, reg: &Rc<Reg>) -> Val {
    let obj = ctx.new_object(2);
    let r = reg.clone();
    let list = ctx.new_local_fn("List", move |ctx, _| {
        let items = (r.actions.iter())
            .map(|action| {
                Data::Map(
                    [("id", &action.id), ("title", &action.title)]
                        .into_iter()
                        .map(|(k, v)| (k.to_owned(), Data::String(v.clone())))
                        .collect(),
                )
            })
            .collect();
        Ok(Data::List(items).to_val(ctx))
    });
    ctx.obj_set_str(obj, "List", list);
    let r = reg.clone();
    let run = ctx.new_local_fn("Run", move |ctx, args| {
        if !r.gesture.get() {
            return Err(ctx.error("Actions.Run runs only from a press"));
        }
        let wanted = ctx.as_str(args.get(0)).unwrap_or_default();
        // Only this plugin's own [[actions]]: the id names nothing else.
        let action = r.actions.iter().find(|action| action.id == wanted).cloned();
        let Some(action) = action else {
            return Err(ctx.error(&format!("{} has no action {wanted}", r.plugin)));
        };
        r.ask(Request::Run(action)).map_err(|why| ctx.error(why))?;
        Ok(Val::UNDEFINED)
    });
    ctx.obj_set_str(obj, "Run", run);
    obj
}
