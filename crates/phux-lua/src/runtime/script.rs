//! Running a script: its top level, then its handlers and timers until it
//! stops.

use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use mlua::{Function, Value as LuaValue};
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
            if let Some(code) = self.run_due_timers() {
                return code;
            }
            let next = self.next_timer();
            if next.is_none() && self.state.handlers.borrow().is_empty() {
                return 0;
            }
            let wake = [next, end].into_iter().flatten().min();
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
        let mut due = Vec::new();
        self.state.timers.borrow_mut().retain_mut(|timer| {
            if timer.due > now {
                return true;
            }
            due.push(Rc::clone(&timer.func));
            let Some(every) = timer.every else {
                return false;
            };
            // Drop missed ticks.
            timer.due = now + every;
            true
        });
        due.into_iter().find_map(|key| {
            let func = self.lua.registry_value(&key).ok()?;
            let mut scope = Scope::new(Origin::Timer);
            scope.session_id.clone_from(&self.state.options.session_id);
            scope.block_id.clone_from(&self.state.options.block_id);
            self.call_handler(&func, scope, None)
        })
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
        matching.iter().find_map(|func| {
            let mut scope = Scope::new(Origin::Event);
            scope.session_id.clone_from(&event.session_id);
            scope.block_id.clone_from(&event.block_id);
            self.call_handler(func, scope, Some(event))
        })
    }

    /// Calls a timer or handler; reports a failure and returns an exit code
    /// when the script must stop.
    fn call_handler(
        &self,
        func: &Function,
        scope: Scope,
        event: Option<&HostEvent>,
    ) -> Option<i32> {
        let ctx = crate::api::ctx_table(&self.lua, &scope);
        self.push_frame(scope, None, false);
        let result = ctx.and_then(|ctx| match event {
            Some(event) => {
                let ev = json::to_lua(&self.lua, &Value::Object(event.fields.clone()))?;
                func.call::<()>((ctx, ev))
            }
            None => func.call::<()>(ctx),
        });
        self.pop_frame();
        if let Some(code) = self.state.stop.get() {
            return Some(code);
        }
        if let Err(e) = result {
            let hook = event.map_or("timer", |ev| ev.name.as_str());
            let message = format!("{hook}: {}", self.state.describe(&e));
            self.state.host.log(Level::Error, &message);
            return self.state.options.fail_fast.then_some(1);
        }
        None
    }
}
