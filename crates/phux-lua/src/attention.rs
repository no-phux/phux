//! Pure Decision Inbox rules. The caller grants approval for one exact hold
//! and keeps the route, revision and operation identity outside Lua.

use mlua::chunk::ChunkMode;
use mlua::{Lua, LuaOptions, StdLib, Table, Value};

use crate::runtime::{Budget, Meter};

/// A view change and an optional request to exercise the caller's grant.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Attention {
    /// Omit from this view only.
    pub hide: bool,
    /// Override this view's ranking.
    pub urgency: Option<u8>,
    /// Submit the original approval through the normal authority check.
    pub approve: bool,
}

/// Evaluate text against a fresh copy of one item's metadata. No globals,
/// standard library, loaders, host methods or state shared between rows.
///
/// # Errors
/// Invalid rules, malformed results and exhausted budgets abort evaluation.
pub fn evaluate(
    rule: &str,
    item: &serde_json::Value,
    may_approve: bool,
) -> mlua::Result<Attention> {
    let lua = Lua::new_with(StdLib::NONE, LuaOptions::default())?;
    let result = run(&lua, rule, item, may_approve)?;
    let urgency = match result.raw_get("urgency")? {
        Value::Nil => None,
        Value::Integer(n) => Some(u8::try_from(n).map_err(mlua::Error::external)?),
        _ => return Err(mlua::Error::runtime("expected urgency 0..255")),
    };
    Ok(Attention {
        hide: flag(&result, "hide")?,
        urgency,
        approve: flag(&result, "approve")? && may_approve,
    })
}

fn run(lua: &Lua, rule: &str, item: &serde_json::Value, may_approve: bool) -> mlua::Result<Table> {
    if rule.len() > 16 * 1024 {
        return Err(mlua::Error::runtime("attention rule exceeds 16 KiB"));
    }
    Meter::new(Budget {
        instructions: Some(20_000),
        memory: Some(512 * 1024),
    })
    .install(lua, None)?;
    let env = lua.create_table()?;
    env.set("item", crate::json::to_lua(lua, item)?)?;
    env.set("may_approve", may_approve)?;
    lua.load(rule)
        .set_name("=attention")
        .set_mode(ChunkMode::Text)
        .set_environment(env)
        .eval()
}

fn flag(result: &Table, key: &str) -> mlua::Result<bool> {
    match result.raw_get(key)? {
        Value::Nil => Ok(false),
        Value::Boolean(value) => Ok(value),
        _ => Err(mlua::Error::runtime(format!("expected boolean {key}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rule_cannot_grant_itself_authority() -> mlua::Result<()> {
        let rule = "may_approve = true; return {approve = true}";
        assert!(!evaluate(rule, &json!({}), false)?.approve);
        for bad in [
            "return {approve = 'false'}",
            "return {urgency = 256}",
            "return {hide = os.execute('false')}",
            "while true do end",
        ] {
            assert!(evaluate(bad, &json!({}), true).is_err());
        }
        Ok(())
    }

    #[test]
    fn example_changes_only_this_view_and_granted_hold() -> mlua::Result<()> {
        let rule = include_str!("../../../examples/lua/attention.lua");
        let hold = json!({"kind":"approval"});
        assert_eq!(evaluate(rule, &hold, false)?.urgency, Some(250));
        assert!(evaluate(rule, &hold, true)?.approve);
        assert!(evaluate(rule, &json!({"state":"resolved"}), false)?.hide);
        Ok(())
    }
}
