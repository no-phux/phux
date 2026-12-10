//! Instruction, memory, and time budgets.
//!
//! A host that runs Lua it didn't write, such as a plugin, needs the Lua to
//! give the thread back. A [`Budget`] caps the instructions one piece of
//! work may run (loading a file, an action, a key function, a handler, a
//! timer) and the memory the Lua state may hold. Running past either stops
//! the work with an error that says which budget ran out.
//!
//! The instruction count comes from a hook every [`STEP`] instructions. Lua
//! 5.1 gives a coroutine its creator's hook, so coroutines are counted too.
//! Once a budget trips, `pcall`, `xpcall`, and `coroutine.resume` raise the
//! error again as they return, so Lua can't catch it and carry on.
//!
//! A single call into C, such as `string.find` with a slow pattern, runs no
//! instructions: the instruction budget can't stop one.

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;
use std::time::{Duration, Instant};

use mlua::{Function, Lua, MultiValue, Table};

/// How often the hook counts, in instructions.
const STEP: u32 = 1000;

/// Limits on what Lua may use. The default has none, as in Rex.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Budget {
    /// Lua instructions one piece of work may run, counted in steps of a
    /// thousand. Work started from inside other work, such as an action
    /// `rex.invoke` runs, shares its budget.
    pub instructions: Option<u64>,
    /// Bytes the Lua state may hold beyond what it held when the runtime was
    /// made, garbage not yet collected included.
    pub memory: Option<usize>,
}

impl Budget {
    /// The budget for a plugin unless its host says otherwise: 50 million
    /// instructions per piece of work (about half a second) and 64 MiB.
    pub const PLUGIN: Self = Self {
        instructions: Some(50_000_000),
        memory: Some(64 << 20),
    };
}

/// Which budget ran out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exceeded {
    /// [`Budget::instructions`].
    Instructions(u64),
    /// [`Budget::memory`].
    Memory(usize),
    /// [`crate::Options::load_budget`].
    Time(Duration),
}

impl fmt::Display for Exceeded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Instructions(limit) => write!(
                f,
                "budget exceeded: instructions: the work ran more than {limit} Lua instructions"
            ),
            Self::Memory(limit) => write!(
                f,
                "budget exceeded: memory: Lua used more than {limit} bytes"
            ),
            Self::Time(limit) => {
                write!(f, "loading took longer than {}s", limit.as_secs_f64())
            }
        }
    }
}

impl std::error::Error for Exceeded {}

/// Counts the work running now against the budget.
#[derive(Debug, Default)]
pub(crate) struct Meter {
    instructions: Option<u64>,
    memory: Option<usize>,
    /// The load budget, while a file loads.
    deadline: Cell<Option<(Instant, Duration)>>,
    used: Cell<u64>,
    /// Nested work running now; the count starts over at the outermost.
    depth: Cell<u32>,
    tripped: Cell<Option<Exceeded>>,
}

impl Meter {
    /// A meter for `budget`, counting nothing until [`Self::install`].
    pub(crate) fn new(budget: Budget) -> Rc<Self> {
        Rc::new(Self {
            instructions: budget.instructions,
            memory: budget.memory,
            ..Self::default()
        })
    }

    /// Starts counting in `lua`, if there is anything to count. Call it once
    /// the `rex` API is built: the memory budget is on top of what `lua`
    /// holds now.
    pub(crate) fn install(
        self: &Rc<Self>,
        lua: &Lua,
        load_budget: Option<Duration>,
    ) -> mlua::Result<()> {
        if let Some(memory) = self.memory {
            lua.set_memory_limit(lua.used_memory().saturating_add(memory))?;
        }
        if self.instructions.is_none() && load_budget.is_none() {
            return Ok(());
        }
        let hooked = Rc::clone(self);
        lua.set_global_hook(
            mlua::HookTriggers::new().every_nth_instruction(STEP),
            move |_, _| hooked.tick(),
        )?;
        guard(lua, self)
    }

    fn tick(&self) -> mlua::Result<mlua::VmState> {
        self.check()?;
        let used = self.used.get().saturating_add(u64::from(STEP));
        self.used.set(used);
        if let Some(limit) = self.instructions.filter(|limit| used > *limit) {
            return Err(self.trip(Exceeded::Instructions(limit)));
        }
        if let Some((deadline, limit)) = self.deadline.get()
            && Instant::now() >= deadline
        {
            return Err(self.trip(Exceeded::Time(limit)));
        }
        Ok(mlua::VmState::Continue)
    }

    fn trip(&self, exceeded: Exceeded) -> mlua::Error {
        self.tripped.set(Some(exceeded));
        mlua::Error::external(exceeded)
    }

    /// The error again, once a budget has tripped in this piece of work.
    fn check(&self) -> mlua::Result<()> {
        self.tripped
            .get()
            .map_or(Ok(()), |exceeded| Err(mlua::Error::external(exceeded)))
    }

    /// Starts a piece of work, or work inside one.
    pub(crate) fn enter(&self) {
        let depth = self.depth.get();
        if depth == 0 {
            self.used.set(0);
            self.tripped.set(None);
        }
        self.depth.set(depth + 1);
    }

    /// Ends what [`Self::enter`] started.
    pub(crate) fn leave(&self) {
        self.depth.set(self.depth.get().saturating_sub(1));
    }

    /// Stops a file that loads for longer than `limit`.
    pub(crate) fn start_deadline(&self, limit: Duration) -> Instant {
        let deadline = Instant::now() + limit;
        self.deadline.set(Some((deadline, limit)));
        deadline
    }

    pub(crate) fn end_deadline(&self) {
        self.deadline.set(None);
    }

    /// The budget that stopped `error`, if one did.
    pub(crate) fn exceeded(&self, error: &mlua::Error) -> Option<Exceeded> {
        if let Some(exceeded) = self.tripped.get() {
            return Some(exceeded);
        }
        let memory = self.memory?;
        is_memory(error).then_some(Exceeded::Memory(memory))
    }
}

fn is_memory(error: &mlua::Error) -> bool {
    match error {
        mlua::Error::MemoryError(_) => true,
        mlua::Error::CallbackError { cause, .. } => is_memory(cause),
        mlua::Error::RuntimeError(message) => message.starts_with("not enough memory"),
        _ => false,
    }
}

/// Makes `pcall`, `xpcall`, and `coroutine.resume` raise a tripped budget
/// again as they return.
fn guard(lua: &Lua, meter: &Rc<Meter>) -> mlua::Result<()> {
    let globals = lua.globals();
    rewrap(lua, &globals, "pcall", meter)?;
    rewrap(lua, &globals, "xpcall", meter)?;
    if let Ok(coroutine) = globals.get::<Table>("coroutine") {
        rewrap(lua, &coroutine, "resume", meter)?;
    }
    // `debug.sethook()` would take the counting hook away.
    if let Ok(debug) = globals.get::<Table>("debug") {
        debug.set(
            "sethook",
            lua.create_function(|_, _: MultiValue| -> mlua::Result<()> {
                Err(mlua::Error::runtime(
                    "debug.sethook is not available: this Lua runs on a budget, which a hook counts",
                ))
            })?,
        )?;
    }
    Ok(())
}

fn rewrap(lua: &Lua, table: &Table, name: &str, meter: &Rc<Meter>) -> mlua::Result<()> {
    let Ok(original) = table.get::<Function>(name) else {
        return Ok(());
    };
    let meter = Rc::clone(meter);
    let guarded = lua.create_function(move |_, args: MultiValue| {
        let out = original.call::<MultiValue>(args)?;
        meter.check()?;
        Ok(out)
    })?;
    table.set(name, guarded)
}

#[cfg(test)]
mod tests;
