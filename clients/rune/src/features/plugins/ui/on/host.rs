//! What a plugin's VM can reach: the host modules and services, and nothing
//! else. `PsychoScript` gives a script no file system, network, process, or
//! `eval`; everything below is the whole of what the window adds.
//!
//! - `require("@phux/plugin")`: `define(setup)` (and `defineWindow`, so an
//!   OpenCode-shaped entry module loads), `contract`.
//! - `require("@phux/ui")`: Rune's `@rune/ui` elements (`@opencode/ui` and
//!   `@opencode/plugin` name the same two modules).
//! - `ctx.AddSidebarSection`, `ctx.AddStatusItem`, `ctx.AddCommand`,
//!   `ctx.BindHotState`, `ctx.GetService`.
//! - `Panes` (`panes.read`: `List`; `panes.focus`: `Focus`) and `Actions`
//!   (`actions.run`: `List`, `Run`), each only with its capability granted.
//!
//! `Focus` and `Run` ask the window to act, and only while an entry the
//! person caused runs: a pointer press or a key on something the plugin
//! drew, or one of its palette commands. A timer, a render, a hover and
//! setup are refused. The window applies the ask after the entry returns,
//! the last `Focus` winning and one `Run` at most.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use phux_protocol::ids::ResourceId;
use rune::Color;
use rune_psychoscript::{Data, HostCtx, JsError, JsFn, JsResult, LogLevel, ScriptOptions, Val};

use super::load::Action;
use crate::desk::Desk;

/// The contract this window implements (`[ui] contract`).
pub(crate) const CONTRACT: &str = phux_config::plugin::UI_CONTRACT;
/// Longest one entry into a plugin may run before the plugin is stopped:
/// rune-psychoscript's default 250 ms is a quarter-second frozen window.
pub(crate) const TIME_LIMIT: Duration = Duration::from_millis(50);
/// Most heap one plugin may hold.
pub(crate) const MEMORY_LIMIT: usize = 16 << 20;
/// Most sidebar sections one plugin adds.
pub(crate) const MAX_SECTIONS: usize = 4;
/// Most title bar items one plugin adds.
pub(crate) const MAX_STATUS: usize = 2;
/// Most palette commands one plugin adds.
pub(crate) const MAX_COMMANDS: usize = 16;
/// Most log lines kept per plugin.
pub(crate) const MAX_LOG: usize = 64;
/// Longest log line kept, in characters; the rest is cut.
pub(crate) const MAX_LOG_LINE: usize = 1000;

pub(crate) struct Section {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) render: JsFn,
}

pub(crate) struct Status {
    pub(crate) id: String,
    pub(crate) render: JsFn,
}

pub(crate) struct Command {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) run: JsFn,
}

/// One terminal of the selected session as `Panes.List()` gives it: what
/// a `[[sidebar]]` format reads, and whether the window shows it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct PaneFact {
    pub(crate) id: ResourceId,
    pub(crate) session: String,
    pub(crate) index: usize,
    pub(crate) window: String,
    pub(crate) title: Option<String>,
    pub(crate) cwd: Option<String>,
    pub(crate) exit: Option<i32>,
    pub(crate) agent: Option<String>,
    pub(crate) state: Option<&'static str>,
    pub(crate) focused: bool,
}

impl PaneFact {
    fn data(&self) -> Data {
        let text = |value: &Option<String>| value.clone().map_or(Data::Nil, Data::String);
        let fields = [
            ("id", Data::String(self.id.to_string())),
            ("session", Data::String(self.session.clone())),
            (
                "index",
                Data::Integer(i64::try_from(self.index).unwrap_or(i64::MAX)),
            ),
            ("window", Data::String(self.window.clone())),
            ("title", text(&self.title)),
            ("cwd", text(&self.cwd)),
            (
                "exit",
                self.exit
                    .map_or(Data::Nil, |code| Data::Integer(code.into())),
            ),
            ("agent", text(&self.agent)),
            (
                "state",
                self.state.map_or(Data::Nil, |s| Data::String(s.to_owned())),
            ),
            ("focused", Data::Bool(self.focused)),
        ];
        Data::Map(fields.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
    }
}

/// What a plugin asked of the window inside a gesture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Request {
    Focus(ResourceId, String),
    Run(Action),
}

/// The host state one plugin's bindings share.
#[derive(Default)]
pub(crate) struct Reg {
    pub(crate) plugin: String,
    grants: Vec<String>,
    actions: Vec<Action>,
    pub(crate) sections: RefCell<Vec<Section>>,
    pub(crate) statuses: RefCell<Vec<Status>>,
    pub(crate) commands: RefCell<Vec<Command>>,
    hot: RefCell<Option<(JsFn, JsFn)>>,
    /// The facts `Panes.List()` reads: copied in each poll, never borrowed.
    pub(crate) panes: RefCell<Vec<PaneFact>>,
    /// Changes when the facts or the theme do, so memoized renders redo.
    pub(crate) facts: Cell<u64>,
    /// The window's colours under the names `@rune/ui` props use.
    pub(crate) ink: RefCell<Vec<(&'static str, Color)>>,
    /// True only while an entry the person caused runs.
    gesture: Cell<bool>,
    requests: RefCell<Vec<Request>>,
    pub(crate) log: RefCell<Vec<(LogLevel, String)>>,
    /// Why the plugin stopped: an entry ran past its time or memory.
    pub(crate) breach: RefCell<Option<String>>,
}

impl Reg {
    pub(crate) fn new(plugin: &str, grants: &[String], actions: &[Action]) -> Rc<Self> {
        Rc::new(Self {
            plugin: plugin.to_owned(),
            grants: grants.to_vec(),
            actions: actions.to_vec(),
            ..Self::default()
        })
    }

    fn granted(&self, capability: &str) -> bool {
        self.grants.iter().any(|grant| grant == capability)
    }

    /// Run `entry` as a gesture (`true`) or not, then hand back what it
    /// asked for. Nested entries keep the outer one's answer.
    pub(crate) fn during<R>(&self, gesture: bool, entry: impl FnOnce() -> R) -> (R, Vec<Request>) {
        let outer = self.gesture.replace(gesture);
        let out = entry();
        self.gesture.set(outer);
        let asked = if outer {
            Vec::new()
        } else {
            std::mem::take(&mut *self.requests.borrow_mut())
        };
        (out, asked)
    }

    /// Drop anything asked outside a gesture (it was refused already; this
    /// is the belt to that brace).
    pub(crate) fn forget_requests(&self) {
        self.requests.borrow_mut().clear();
    }

    fn ask(&self, request: Request) -> Result<(), &'static str> {
        let mut requests = self.requests.borrow_mut();
        match &request {
            Request::Focus(..) => requests.retain(|r| !matches!(r, Request::Focus(..))),
            Request::Run(_) if requests.iter().any(|r| matches!(r, Request::Run(_))) => {
                return Err("one action runs per press");
            }
            Request::Run(_) => {}
        }
        requests.push(request);
        Ok(())
    }

    fn note(&self, level: LogLevel, line: &str) {
        if is_breach(line) && self.breach.borrow().is_none() {
            *self.breach.borrow_mut() = Some(line.lines().last().unwrap_or(line).to_owned());
        }
        let mut log = self.log.borrow_mut();
        if log.len() == MAX_LOG {
            log.remove(0);
        }
        log.push((level, clip(line)));
    }
}

/// `line`, cut to [`MAX_LOG_LINE`] characters.
fn clip(line: &str) -> String {
    match line.char_indices().nth(MAX_LOG_LINE) {
        Some((at, _)) => format!("{}…", &line[..at]),
        None => line.to_owned(),
    }
}

/// Whether a log line is `PsychoScript` cutting off an entry that ran past
/// [`TIME_LIMIT`] or [`MEMORY_LIMIT`].
fn is_breach(line: &str) -> bool {
    line.contains("ran longer than") || line.contains("exceeded its memory limit")
}

/// Whether the entry `tx` came with is one the person caused: a pointer
/// press, or a key (a key handler, or Return or Space on a control). A
/// hover, a scroll's rows and an assistive technology's invoke come with
/// neither and are refused.
pub(crate) fn is_gesture(tx: Option<&rune::Tx>) -> bool {
    tx.is_some_and(|tx| tx.press_point().is_some() || tx.by_keys())
}

/// Do what a gesture asked: show a pane of this session, or run one of
/// the plugin's own actions through the window's action runner.
pub(crate) fn apply(desk: &mut Desk, plugin: &str, asked: Vec<Request>) {
    for request in asked {
        match request {
            Request::Focus(id, session) => desk.show(&id, &session),
            Request::Run(action) => desk.run_plugin_action_as(
                phux_plugin::ConfiguredAction {
                    plugin: plugin.to_owned(),
                    id: action.id,
                    title: action.title,
                },
                phux_plugin::ActionSource::RunePlugin,
            ),
        }
    }
}

/// The options every plugin's script runs under.
pub(crate) fn options(reg: &Rc<Reg>) -> ScriptOptions {
    let (setup, start_reg, around, log, ink) = (
        reg.clone(),
        reg.clone(),
        reg.clone(),
        reg.clone(),
        reg.clone(),
    );
    ScriptOptions::new()
        .time_limit(TIME_LIMIT)
        .memory_limit(MEMORY_LIMIT)
        // An unknown prop is a warning in the log, not a stopped plugin.
        .strict_props(false)
        .palette(Rc::new(move |name, _dark| {
            let ink = ink.ink.borrow();
            ink.iter().find(|(n, _)| *n == name).map(|(_, color)| *color)
        }))
        .setup(move |host| {
            let plugin = plugin_module(host.ctx(), &setup);
            host.register_module("@phux/plugin", plugin);
            host.register_module("@opencode/plugin", plugin);
            if let Some(ui) = host.get_module("@rune/ui") {
                host.register_module("@phux/ui", ui);
                host.register_module("@opencode/ui", ui);
            }
            Ok(())
        })
        .start(move |ctx, module, _vm| start(ctx, module, &start_reg))
        .around(move |state, mut tx, run| {
            let gesture = is_gesture(tx.as_deref());
            let ((), asked) = around.during(gesture, || run(tx.as_deref_mut()));
            if let Some(desk) = state.downcast_mut::<Desk>() {
                apply(desk, &around.plugin, asked);
            }
        })
        .on_log(move |level, line| log.note(level, line))
}

/// `@phux/plugin`: `define(setup)` returns the module the host starts.
fn plugin_module(ctx: &mut HostCtx<'_>, reg: &Rc<Reg>) -> Val {
    let r = reg.clone();
    let define = ctx.new_local_fn("define", move |ctx, args| {
        let setup = args.get(0);
        if !ctx.is_fn(setup) {
            return Err(ctx.type_error("plugin.define needs a setup function"));
        }
        let module = ctx.new_object(3);
        ctx.obj_set_str(module, "__setup", setup);
        let (saving, loading) = (r.clone(), r.clone());
        let save = ctx.new_local_fn("saveHotState", move |ctx, _| {
            let save = saving.hot.borrow().as_ref().map(|(save, _)| save.val(ctx));
            save.map_or(Ok(Val::NULL), |f| ctx.call_fn_val(f, Val::UNDEFINED, &[]))
        });
        let load = ctx.new_local_fn("loadHotState", move |ctx, args| {
            let load = loading.hot.borrow().as_ref().map(|(_, load)| load.val(ctx));
            load.map_or(Ok(Val::UNDEFINED), |f| {
                ctx.call_fn_val(f, Val::UNDEFINED, &[args.get(0)])
            })
        });
        ctx.obj_set_str(module, "saveHotState", save);
        ctx.obj_set_str(module, "loadHotState", load);
        Ok(module)
    });
    let obj = ctx.new_object(3);
    let contract = ctx.new_str(CONTRACT);
    ctx.obj_set_str(obj, "contract", contract);
    ctx.obj_set_str(obj, "define", define);
    ctx.obj_set_str(obj, "defineWindow", define);
    obj
}

fn str_field(ctx: &HostCtx<'_>, obj: Val, name: &str) -> Option<String> {
    ctx.obj_get_str(obj, name).and_then(|v| ctx.as_str(v))
}

fn fn_field(ctx: &mut HostCtx<'_>, obj: Val, name: &str) -> Option<JsFn> {
    let v = ctx.obj_get_str(obj, name)?;
    if ctx.is_fn(v) {
        JsFn::pin(ctx, v)
    } else {
        None
    }
}

/// Runs the entry module's setup with a fresh context: every start and
/// reload begins from no contributions, as the VM they lived in is gone.
fn start(ctx: &mut HostCtx<'_>, module: Val, reg: &Rc<Reg>) -> JsResult<()> {
    reg.sections.borrow_mut().clear();
    reg.statuses.borrow_mut().clear();
    reg.commands.borrow_mut().clear();
    *reg.hot.borrow_mut() = None;
    let setup = ctx
        .obj_get_str(module, "__setup")
        .filter(|v| ctx.is_fn(*v))
        .ok_or_else(|| {
            JsError::runtime("the entry module must export plugin.define(function (ctx) { ... })")
        })?;
    let pctx = plugin_ctx(ctx, reg);
    // Setup is never a gesture, whatever entry started it.
    let (ran, _) = reg.during(false, || ctx.call_fn_val(setup, Val::UNDEFINED, &[pctx]));
    ran.map_err(|e| JsError::runtime(ctx.format_val(e)))?;
    Ok(())
}

/// `{ id, title?, <fn> }` from a contribution's spec.
fn spec(
    ctx: &mut HostCtx<'_>,
    spec: Val,
    call: &str,
    f: &str,
) -> Result<(String, String, JsFn), Val> {
    let (Some(id), Some(run)) = (str_field(ctx, spec, "id"), fn_field(ctx, spec, f)) else {
        return Err(ctx.type_error(&format!("{call} needs {{ id, {f} }}")));
    };
    let title = str_field(ctx, spec, "title").unwrap_or_else(|| id.clone());
    Ok((id, title, run))
}

fn plugin_ctx(ctx: &mut HostCtx<'_>, reg: &Rc<Reg>) -> Val {
    let obj = ctx.new_object(8);
    let id = ctx.new_str(&reg.plugin);
    ctx.obj_set_str(obj, "id", id);
    let contract = ctx.new_str(CONTRACT);
    ctx.obj_set_str(obj, "contract", contract);

    let r = reg.clone();
    let add = ctx.new_local_fn("AddSidebarSection", move |ctx, args| {
        let (id, title, render) = spec(ctx, args.get(0), "AddSidebarSection", "render")?;
        let mut sections = r.sections.borrow_mut();
        if sections.len() >= MAX_SECTIONS {
            return Err(ctx.error(&format!(
                "a plugin adds at most {MAX_SECTIONS} sidebar sections"
            )));
        }
        sections.push(Section { id, title, render });
        Ok(Val::UNDEFINED)
    });
    ctx.obj_set_str(obj, "AddSidebarSection", add);

    let r = reg.clone();
    let add = ctx.new_local_fn("AddStatusItem", move |ctx, args| {
        let (id, _, render) = spec(ctx, args.get(0), "AddStatusItem", "render")?;
        let mut statuses = r.statuses.borrow_mut();
        if statuses.len() >= MAX_STATUS {
            return Err(ctx.error(&format!("a plugin adds at most {MAX_STATUS} status items")));
        }
        statuses.push(Status { id, render });
        Ok(Val::UNDEFINED)
    });
    ctx.obj_set_str(obj, "AddStatusItem", add);

    let r = reg.clone();
    let add = ctx.new_local_fn("AddCommand", move |ctx, args| {
        let (id, title, run) = spec(ctx, args.get(0), "AddCommand", "run")?;
        let mut commands = r.commands.borrow_mut();
        if commands.len() >= MAX_COMMANDS {
            return Err(ctx.error(&format!("a plugin adds at most {MAX_COMMANDS} commands")));
        }
        commands.push(Command { id, title, run });
        Ok(Val::UNDEFINED)
    });
    ctx.obj_set_str(obj, "AddCommand", add);

    let r = reg.clone();
    let bind = ctx.new_local_fn("BindHotState", move |ctx, args| {
        if let (Some(save), Some(load)) = (JsFn::pin(ctx, args.get(0)), JsFn::pin(ctx, args.get(1)))
        {
            *r.hot.borrow_mut() = Some((save, load));
        }
        Ok(Val::UNDEFINED)
    });
    ctx.obj_set_str(obj, "BindHotState", bind);

    let r = reg.clone();
    let get = ctx.new_local_fn("GetService", move |ctx, args| {
        let name = ctx.as_str(args.get(0)).unwrap_or_default();
        match name.as_str() {
            "Panes" if r.granted("panes.read") || r.granted("panes.focus") => {
                Ok(panes_service(ctx, &r))
            }
            "Actions" if r.granted("actions.run") => Ok(actions_service(ctx, &r)),
            "Panes" => Err(ctx.error(
                "Panes is not granted: add \"panes.read\" or \"panes.focus\" to [ui] capabilities",
            )),
            "Actions" => {
                Err(ctx.error("Actions is not granted: add \"actions.run\" to [ui] capabilities"))
            }
            other => Err(ctx.error(&format!("no service {other} in contract {CONTRACT}"))),
        }
    });
    ctx.obj_set_str(obj, "GetService", get);
    obj
}

fn panes_service(ctx: &mut HostCtx<'_>, reg: &Rc<Reg>) -> Val {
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

fn actions_service(ctx: &mut HostCtx<'_>, reg: &Rc<Reg>) -> Val {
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
