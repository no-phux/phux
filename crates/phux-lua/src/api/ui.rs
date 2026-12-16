//! `rex.ui.input` and `rex.ui.pick`: ask the person, through the host.

use std::collections::HashSet;
use std::rc::Rc;

use mlua::{Lua, MultiValue, Table, Value as LuaValue};

use super::at_load;
use crate::host::{Answer, PickItem, Prompt, PromptText};
use crate::runtime::{Kind, State, caller};

const MAX_ITEMS: usize = 2000;
const ICONS: &[&str] = &[
    "document", "folder", "branch", "terminal", "code", "server", "database", "package", "globe",
    "link", "person", "tag", "clock", "star", "gear", "plus",
];

pub(super) fn install(lua: &Lua, rex: &Table, state: &Rc<State>) -> mlua::Result<()> {
    let ui = lua.create_table()?;
    let st = Rc::clone(state);
    ui.set(
        "input",
        lua.create_function(move |lua, spec: Table| {
            let text = prompt_text(&spec, "rex.ui.input")?;
            ask(lua, &st, &Prompt::Input(text))
        })?,
    )?;
    let st = Rc::clone(state);
    ui.set(
        "pick",
        lua.create_function(move |lua, spec: Table| {
            let prompt = pick(lua, &st, &spec)?;
            ask(lua, &st, &prompt)
        })?,
    )?;
    rex.set("ui", ui)
}

fn prompt_text(spec: &Table, what: &str) -> mlua::Result<PromptText> {
    let title: String = spec
        .get::<Option<String>>("title")?
        .ok_or_else(|| mlua::Error::runtime(format!("{what}: title is required")))?;
    let timeout = spec.get::<Option<f64>>("timeout")?.unwrap_or(300.0);
    if !(timeout > 0.0 && timeout <= 3600.0) {
        return Err(mlua::Error::runtime(format!(
            "{what}: timeout must be greater than 0 and at most 3600 seconds, got {timeout}"
        )));
    }
    Ok(PromptText {
        title,
        placeholder: spec.get("placeholder")?,
        value: spec.get("value")?,
        confirm: spec.get("confirm")?,
        timeout,
    })
}

fn item(lua: &Lua, state: &State, value: LuaValue, index: usize) -> mlua::Result<PickItem> {
    match value {
        LuaValue::String(s) => {
            let s = s.to_string_lossy();
            Ok(PickItem {
                id: s.clone(),
                title: s,
                subtitle: None,
                icon: None,
                detail: None,
                selected: false,
            })
        }
        LuaValue::Table(t) => {
            let id: String = t.get::<Option<String>>("id")?.ok_or_else(|| {
                mlua::Error::runtime(format!("rex.ui.pick: items[{index}] needs an id"))
            })?;
            let icon: Option<String> = t.get("icon")?;
            let icon = icon.filter(|name| {
                let known = ICONS.contains(&name.as_str());
                if !known {
                    state.warn(
                        caller(lua),
                        format!("rex.ui.pick: unknown icon {name:?} is ignored"),
                    );
                }
                known
            });
            Ok(PickItem {
                title: t
                    .get::<Option<String>>("title")?
                    .unwrap_or_else(|| id.clone()),
                id,
                subtitle: t.get("subtitle")?,
                icon,
                detail: t.get("detail")?,
                selected: t.get::<Option<bool>>("selected")?.unwrap_or(false),
            })
        }
        other => Err(mlua::Error::runtime(format!(
            "rex.ui.pick: items[{index}] must be a string or a table, got {}",
            other.type_name()
        ))),
    }
}

fn pick(lua: &Lua, state: &State, spec: &Table) -> mlua::Result<Prompt> {
    let text = prompt_text(spec, "rex.ui.pick")?;
    let multiple = spec.get::<Option<bool>>("multiple")?.unwrap_or(false);
    let allow_other = spec.get::<Option<bool>>("allow_other")?.unwrap_or(false);
    if multiple && allow_other {
        return Err(mlua::Error::runtime(
            "rex.ui.pick: allow_other can't be combined with multiple",
        ));
    }
    let list: Table = spec
        .get::<Option<Table>>("items")?
        .ok_or_else(|| mlua::Error::runtime("rex.ui.pick: items is required"))?;
    Ok(Prompt::Pick {
        text,
        items: pick_items(lua, state, &list)?,
        multiple,
        allow_other,
    })
}

fn picker_len(list: &Table) -> mlua::Result<usize> {
    let count = list.raw_len();
    if count > MAX_ITEMS {
        return Err(mlua::Error::runtime(format!(
            "rex.ui.pick: items has {count} entries, and the most a prompt can list is {MAX_ITEMS}"
        )));
    }
    // Lua's length is a border, not a count. A later numeric key can sit
    // beyond that border and would silently disappear from the prompt.
    list.for_each::<LuaValue, LuaValue>(|key, _| {
        let LuaValue::Integer(index) = key else {
            return Err(mlua::Error::runtime("rex.ui.pick: items must be a list indexed from 1"));
        };
        if !usize::try_from(index).is_ok_and(|i| (1..=count).contains(&i)) {
            return Err(mlua::Error::runtime(format!(
                "rex.ui.pick: items[{index}] is outside the list; use consecutive indices starting at 1"
            )));
        }
        Ok(())
    })?;
    Ok(count)
}

fn pick_items(lua: &Lua, state: &State, list: &Table) -> mlua::Result<Vec<PickItem>> {
    let count = picker_len(list)?;
    let mut items = Vec::with_capacity(count);
    let mut seen = HashSet::with_capacity(count);
    for index in 1..=count {
        let item = item(lua, state, list.raw_get(index)?, index)?;
        if !seen.insert(item.id.clone()) {
            return Err(mlua::Error::runtime(format!(
                "rex.ui.pick: items[{index}] has the id {:?}, which an earlier item has too",
                item.id
            )));
        }
        items.push(item);
    }
    Ok(items)
}

fn ask(lua: &Lua, state: &State, prompt: &Prompt) -> mlua::Result<MultiValue> {
    if state.kind == Kind::Config && at_load(state) {
        return Err(mlua::Error::runtime(
            "a prompt can only be shown from the body of an action, not while the file loads",
        ));
    }
    let scope = state.scope();
    let value = match state.host.prompt(prompt, &scope) {
        Answer::Text(text) | Answer::Id(text) => LuaValue::String(lua.create_string(text)?),
        Answer::Ids(ids) => LuaValue::Table(lua.create_sequence_from(ids)?),
        Answer::Other(text) => {
            let t = lua.create_table()?;
            t.set("text", text)?;
            LuaValue::Table(t)
        }
        Answer::None { reason, detail } => {
            let mut out = vec![LuaValue::Nil, LuaValue::String(lua.create_string(reason)?)];
            if let Some(detail) = detail {
                out.push(LuaValue::String(lua.create_string(detail)?));
            }
            return Ok(MultiValue::from_vec(out));
        }
    };
    Ok(MultiValue::from_vec(vec![value]))
}
