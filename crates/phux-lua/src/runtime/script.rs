//! Running a script: its top level, then its handlers and timers until it
//! stops.

use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use mlua::{Function, RegistryKey, Value as LuaValue};
use serde_json::Value;

use super::{Inbox, Runtime, ScriptEnd};
use crate::host::{HostEvent, Level, Listen, Origin, Scope};
use crate::json;

impl Runtime {
    /// Runs a script file: its top level, then its handlers and timers until
    /// it stops.
    #[must_use]
    pub fn run_script_file(&self, path: &Path) -> ScriptEnd {
        self.add_search_dir(path.parent());
        let chunk = self.chunk(self.lua.load(path.to_path_buf()));
        self.run_script(chunk)
    }

    /// Runs script text, as `rex do -e` does.
    #[must_use]
    pub fn run_script_str(&self, name: &str, code: &str) -> ScriptEnd {
        let chunk = self.chunk(self.lua.load(code).set_name(format!("={name}")));
        self.run_script(chunk)
    }

    fn run_script(&self, chunk: mlua::chunk::Chunk<'_>) -> ScriptEnd {
        let mut scope = Scope::new(Origin::Script);
        scope.session_id.clone_from(&self.state.options.session_id);
        scope.block_id.clone_from(&self.state.options.block_id);
        self.state.loading.set(true);
        self.push_frame(scope, None, false);
        let top = chunk.eval::<LuaValue>();
        self.state.loading.set(false);
        self.pop_frame();
        if let Some(code) = self.state.stop.get() {
            return ScriptEnd {
                code,
                result: Value::Null,
                error: None,
            };
        }
        let result = match top {
            Ok(value) => json::to_json(&value).unwrap_or(Value::Null),
            Err(e) => {
                return ScriptEnd {
                    code: 1,
                    result: Value::Null,
                    error: Some(self.state.describe(&e)),
                };
            }
        };
        let busy =
            !self.state.handlers.borrow().is_empty() || !self.state.timers.borrow().is_empty();
        if !busy {
            return ScriptEnd {
                code: 0,
                result,
                error: None,
            };
        }
        let code = self.event_loop();
        ScriptEnd {
            code,
            result: Value::Null,
            error: None,
        }
    }

    /// Runs handlers and timers until `rex.stop`, `--for`, or nothing is
    /// left to hear.
    fn event_loop(&self) -> i32 {
        let end = self.state.options.run_for.map(|d| Instant::now() + d);
        loop {
            if let Some(code) = self.state.stop.get() {
                return code;
            }
            if end.is_some_and(|end| Instant::now() >= end) {
                return 0;
            }
            if self.state.handlers.borrow().is_empty() && self.state.timers.borrow().is_empty() {
                return 0;
            }
            if let Some(code) = self.run_due_timers() {
                return code;
            }
            let wake = [self.next_timer(), end].into_iter().flatten().min();
            match self.next_message(wake) {
                Some(Inbox::Event(event)) => {
                    if self.ends_listening(&event) {
                        return 0;
                    }
                    if let Some(code) = self.dispatch(&event) {
                        return code;
                    }
                }
                Some(Inbox::Output {
                    handle,
                    stderr,
                    chunk,
                }) => {
                    crate::exec::deliver(&self.lua, &self.state, handle, stderr, &chunk);
                }
                None => {}
            }
        }
    }

    fn next_message(&self, wake: Option<Instant>) -> Option<Inbox> {
        if let Some(event) = self.state.pending.borrow_mut().pop_front() {
            return Some(Inbox::Event(event));
        }
        if let Some((handle, stderr, chunk)) = self.state.output.borrow_mut().pop_front() {
            return Some(Inbox::Output {
                handle,
                stderr,
                chunk,
            });
        }
        let timeout = wake.map_or(Duration::from_millis(250), |w| {
            w.saturating_duration_since(Instant::now())
        });
        self.state.inbox.recv_timeout(timeout).ok()
    }

    /// Whether the last session the script hears is gone.
    fn ends_listening(&self, event: &HostEvent) -> bool {
        if event.name != "session_destroyed" {
            return false;
        }
        let mut listen = self.state.listen.borrow_mut();
        let Listen::Sessions(sessions) = &mut *listen else {
            return false;
        };
        let before = sessions.len();
        sessions.retain(|s| Some(s) != event.session_id.as_ref());
        before > 0 && sessions.is_empty()
    }

    fn next_timer(&self) -> Option<Instant> {
        self.state.timers.borrow().iter().map(|t| t.due).min()
    }

    fn run_due_timers(&self) -> Option<i32> {
        let now = Instant::now();
        let due: Vec<(u64, Rc<RegistryKey>)> = {
            let mut timers = self.state.timers.borrow_mut();
            let fired: Vec<_> = timers
                .iter()
                .filter(|t| t.due <= now)
                .map(|t| (t.id, Rc::clone(&t.func)))
                .collect();
            for timer in timers.iter_mut().filter(|t| t.due <= now) {
                if let Some(every) = timer.every {
                    // Missed ticks are dropped: the next one is a period from now.
                    timer.due = now + every;
                }
            }
            timers.retain(|t| t.every.is_some() || t.due > now);
            fired
        };
        for (_, key) in due {
            let Ok(func) = self.lua.registry_value::<Function>(&key) else {
                continue;
            };
            let mut scope = Scope::new(Origin::Timer);
            scope.session_id.clone_from(&self.state.options.session_id);
            scope.block_id.clone_from(&self.state.options.block_id);
            if let Some(code) = self.call_handler(&func, scope, None) {
                return Some(code);
            }
            if let Some(code) = self.state.stop.get() {
                return Some(code);
            }
        }
        None
    }

    fn dispatch(&self, event: &HostEvent) -> Option<i32> {
        let matching: Vec<Function> = self
            .state
            .handlers
            .borrow()
            .iter()
            .filter(|h| h.event == event.name)
            .filter_map(|h| self.lua.registry_value(&h.func).ok())
            .collect();
        for func in matching {
            let mut scope = Scope::new(Origin::Event);
            scope.session_id.clone_from(&event.session_id);
            scope.block_id.clone_from(&event.block_id);
            let ev = json::to_lua(&self.lua, &Value::Object(event.fields.clone()));
            let code = self.call_handler(&func, scope, ev.ok());
            if code.is_some() || self.state.stop.get().is_some() {
                return code.or_else(|| self.state.stop.get());
            }
        }
        None
    }

    /// Calls a timer or handler; reports a failure and returns an exit code
    /// when the script must stop.
    fn call_handler(&self, func: &Function, scope: Scope, ev: Option<LuaValue>) -> Option<i32> {
        let ctx = crate::api::ctx_table(&self.lua, &scope).ok()?;
        self.push_frame(scope, None, false);
        let result = match ev {
            Some(ev) => func.call::<()>((ctx, ev)),
            None => func.call::<()>(ctx),
        };
        self.pop_frame();
        if let Some(code) = self.state.stop.get() {
            return Some(code);
        }
        if let Err(e) = result {
            self.state.host.log(Level::Error, &self.state.describe(&e));
            if self.state.options.fail_fast {
                return Some(1);
            }
        }
        None
    }
}
