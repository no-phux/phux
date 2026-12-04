//! `[lua]`: the Rex-compatible Lua file clients load (`docs/lua.md`).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// `[lua]`: the Lua file that binds keys and defines actions, as Rex's
/// `init.lua` does.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct LuaCfg {
    /// The file to load, such as `~/.config/rex/init.lua`. Absent, clients
    /// load `init.lua` beside `config.toml` when it exists.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub init: Option<String>,
}

impl LuaCfg {
    /// The file to load: `init`, with `~` expanded and a relative path
    /// taken from `config_dir`, else `config_dir/init.lua` when it exists.
    #[must_use]
    pub fn init_path(&self, config_dir: &Path) -> Option<PathBuf> {
        self.init.as_deref().filter(|s| !s.is_empty()).map_or_else(
            || Some(config_dir.join("init.lua")).filter(|p| p.is_file()),
            |path| Some(expand(path, config_dir)),
        )
    }
}

fn expand(path: &str, config_dir: &Path) -> PathBuf {
    let home = || {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default()
    };
    if path == "~" {
        return home();
    }
    if let Some(rest) = path.strip_prefix("~/") {
        return home().join(rest);
    }
    let path = Path::new(path);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        config_dir.join(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_paths_resolve_against_the_config_dir() {
        let cfg = LuaCfg {
            init: Some("lua/init.lua".to_owned()),
        };
        assert_eq!(
            cfg.init_path(Path::new("/c/phux")),
            Some(PathBuf::from("/c/phux/lua/init.lua"))
        );
        let none = LuaCfg::default();
        assert_eq!(none.init_path(Path::new("/nonexistent/phux")), None);
    }
}
