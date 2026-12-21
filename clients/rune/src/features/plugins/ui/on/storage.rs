//! Each plugin's own small store (`storage`): string keys and JSON values,
//! kept in Rune's preferences area (`sh.phux.rune.plugin-ui.storage`), one
//! entry per plugin id. A script names keys, never a file or a folder, and
//! reaches only its own plugin's entry: the id is the window's, not the
//! script's.
//!
//! A change is kept in memory at once and written within a second, and
//! when the window closes.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use rune::prefs::Prefs;
use rune_psychoscript::{Data, HostCtx, Val};
use serde_json::Value;

use crate::prefs_value;

/// The preferences file the stores live in, apart from the answers.
pub(crate) const PREFS_ID: &str = "sh.phux.rune.plugin-ui.storage";
/// Longest key, in bytes.
pub(crate) const MAX_KEY: usize = 128;
/// Most keys one plugin keeps.
pub(crate) const MAX_KEYS: usize = 256;
/// Largest one value, in bytes of JSON.
pub(crate) const MAX_VALUE: usize = 16 << 10;
/// Most one plugin keeps, keys and values together, in bytes of JSON.
pub(crate) const MAX_TOTAL: usize = 64 << 10;
/// How long a change waits in memory before it is written.
const WRITE_AFTER: Duration = Duration::from_secs(1);

type Entries = BTreeMap<String, Value>;

/// Every plugin's store, read from and written to one preferences file.
pub(crate) struct Store {
    prefs: Prefs,
    /// The stores read so far, by plugin id.
    plugins: BTreeMap<String, Entries>,
    /// Plugins with changes not written yet, and since when.
    dirty: BTreeSet<String>,
    since: Option<Instant>,
}

impl std::fmt::Debug for Store {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Store")
            .field("plugins", &self.plugins.len())
            .field("dirty", &self.dirty.len())
            .finish_non_exhaustive()
    }
}

/// The size `key` and `value` count against a plugin's total.
fn size(key: &str, value: &Value) -> usize {
    key.len() + value.to_string().len()
}

impl Store {
    /// The stores kept in Rune's preferences.
    pub(crate) fn open() -> Self {
        Self::with(Prefs::open(PREFS_ID))
    }

    /// The stores kept in `prefs`.
    pub(crate) const fn with(prefs: Prefs) -> Self {
        Self {
            prefs,
            plugins: BTreeMap::new(),
            dirty: BTreeSet::new(),
            since: None,
        }
    }

    fn entries(&mut self, plugin: &str) -> &mut Entries {
        let prefs = &self.prefs;
        self.plugins
            .entry(plugin.to_owned())
            .or_insert_with(|| prefs_value::get::<Entries>(prefs, plugin).unwrap_or_default())
    }

    pub(crate) fn get(&mut self, plugin: &str, key: &str) -> Option<Value> {
        self.entries(plugin).get(key).cloned()
    }

    pub(crate) fn keys(&mut self, plugin: &str) -> Vec<String> {
        self.entries(plugin).keys().cloned().collect()
    }

    /// Keep `value` under `key` for `plugin`, within the caps.
    pub(crate) fn set(&mut self, plugin: &str, key: &str, value: Value) -> Result<(), String> {
        if key.is_empty() || key.len() > MAX_KEY {
            return Err(format!("a storage key is 1 to {MAX_KEY} bytes"));
        }
        let length = value.to_string().len();
        if length > MAX_VALUE {
            return Err(format!(
                "a stored value is at most {} KiB as JSON, and this one is {length} bytes",
                MAX_VALUE >> 10
            ));
        }
        let entries = self.entries(plugin);
        if !entries.contains_key(key) && entries.len() >= MAX_KEYS {
            return Err(format!("a plugin keeps at most {MAX_KEYS} keys"));
        }
        let others: usize = (entries.iter())
            .filter(|(k, _)| k.as_str() != key)
            .map(|(k, v)| size(k, v))
            .sum();
        if others + size(key, &value) > MAX_TOTAL {
            return Err(format!(
                "a plugin keeps at most {} KiB, keys and values together",
                MAX_TOTAL >> 10
            ));
        }
        entries.insert(key.to_owned(), value);
        self.touch(plugin);
        Ok(())
    }

    pub(crate) fn remove(&mut self, plugin: &str, key: &str) {
        if self.entries(plugin).remove(key).is_some() {
            self.touch(plugin);
        }
    }

    fn touch(&mut self, plugin: &str) {
        self.dirty.insert(plugin.to_owned());
        self.since.get_or_insert_with(Instant::now);
    }

    /// Write the changes that have waited long enough.
    pub(crate) fn flush_due(&mut self) {
        if self
            .since
            .is_some_and(|since| since.elapsed() >= WRITE_AFTER)
        {
            self.flush();
        }
    }

    /// Write every change now.
    pub(crate) fn flush(&mut self) {
        for plugin in std::mem::take(&mut self.dirty) {
            let entries = self.plugins.get(&plugin).cloned().unwrap_or_default();
            // A file that can't be written keeps the change for this run.
            let _ = if entries.is_empty() {
                self.prefs.remove(&plugin)
            } else {
                prefs_value::set(&mut self.prefs, &plugin, &entries)
            };
        }
        self.since = None;
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        self.flush();
    }
}

/// A script's value as JSON; a byte array or a number JSON can't hold is
/// refused.
fn to_json(data: &Data) -> Result<Value, &'static str> {
    Ok(match data {
        Data::Nil => Value::Null,
        Data::Bool(b) => Value::Bool(*b),
        Data::Integer(i) => Value::from(*i),
        Data::Number(n) => {
            Value::Number(serde_json::Number::from_f64(*n).ok_or("a stored number must be finite")?)
        }
        Data::String(s) => Value::String(s.clone()),
        Data::Bytes(_) => return Err("bytes can't be stored: store a string or a list"),
        Data::List(items) => Value::Array(items.iter().map(to_json).collect::<Result<_, _>>()?),
        Data::Map(fields) => Value::Object(
            (fields.iter())
                .map(|(k, v)| Ok((k.clone(), to_json(v)?)))
                .collect::<Result<_, &'static str>>()?,
        ),
    })
}

fn from_json(value: &Value) -> Data {
    match value {
        Value::Null => Data::Nil,
        Value::Bool(b) => Data::Bool(*b),
        Value::Number(n) => n
            .as_i64()
            .map_or_else(|| Data::Number(n.as_f64().unwrap_or(0.0)), Data::Integer),
        Value::String(s) => Data::String(s.clone()),
        Value::Array(items) => Data::List(items.iter().map(from_json).collect()),
        Value::Object(fields) => Data::Map(
            (fields.iter())
                .map(|(k, v)| (k.clone(), from_json(v)))
                .collect(),
        ),
    }
}

/// `Storage`: `Get(key)`, `Set(key, value)`, `Delete(key)` and `Keys()`
/// on `plugin`'s own store. `Set` with `null` or `undefined` deletes.
pub(crate) fn service(ctx: &mut HostCtx<'_>, plugin: &str, store: &Rc<RefCell<Store>>) -> Val {
    let obj = ctx.new_object(4);
    let (id, s) = (plugin.to_owned(), store.clone());
    let get = ctx.new_local_fn("Get", move |ctx, args| {
        let key = ctx.as_str(args.get(0)).unwrap_or_default();
        let value = s.borrow_mut().get(&id, &key);
        Ok(value.map_or(Val::UNDEFINED, |value| from_json(&value).to_val(ctx)))
    });
    ctx.obj_set_str(obj, "Get", get);
    let (id, s) = (plugin.to_owned(), store.clone());
    let set = ctx.new_local_fn("Set", move |ctx, args| {
        let key = ctx.as_str(args.get(0)).unwrap_or_default();
        let value = to_json(&Data::from_val(ctx, args.get(1))).map_err(|why| ctx.error(why))?;
        let mut store = s.borrow_mut();
        if value.is_null() {
            store.remove(&id, &key);
            return Ok(Val::UNDEFINED);
        }
        store.set(&id, &key, value).map_err(|why| ctx.error(&why))?;
        Ok(Val::UNDEFINED)
    });
    ctx.obj_set_str(obj, "Set", set);
    let (id, s) = (plugin.to_owned(), store.clone());
    let delete = ctx.new_local_fn("Delete", move |ctx, args| {
        let key = ctx.as_str(args.get(0)).unwrap_or_default();
        s.borrow_mut().remove(&id, &key);
        Ok(Val::UNDEFINED)
    });
    ctx.obj_set_str(obj, "Delete", delete);
    let (id, s) = (plugin.to_owned(), store.clone());
    let keys = ctx.new_local_fn("Keys", move |ctx, _| {
        let keys = s.borrow_mut().keys(&id);
        Ok(Data::List(keys.into_iter().map(Data::String).collect()).to_val(ctx))
    });
    ctx.obj_set_str(obj, "Keys", keys);
    obj
}
