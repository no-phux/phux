# First-party plugins

Optional functionality implemented as external commands, not code loaded into
the server. The [starter distro](../distros/starter/README.md) enables this set:

| Plugin | Purpose |
| --- | --- |
| [agent-tools](./agent-tools/README.md) | Agent launch templates, pane identity, and integration tools. |
| [continuum](./continuum/README.md) | Save and restore workspace archives, not running processes. |

[nvim](./nvim/README.md) is first-party too, but the starter does not enable it:
one Neovim behind many panes, with `:split` opening a real pane. Install it
with `phux plugin install no-phux/phux/plugins/nvim`. Nor does it enable
[agent-stats](./agent-stats/README.md), an opt-in built-in for tasks finished
and time worked per agent. Or [usage](./usage/README.md), opt-in only,
which publishes vendor plan limits from local sign-ins and contacts only
those vendors. Or [agent-panes](./agent-panes/README.md):
a sidecar beside each coding agent and a crab pond of every agent in the
session.

Each plugin in this table, and `usage`, is also built into the `phux`
binary: switch one on with `phux plugin enable NAME` or
`[builtin-plugins] NAME = true` in `config.toml` ([built-in plugins](../docs/builtin-plugins.md)).

Keep `plugins/` beside `distros/` when copying the bundle. Existing configs
extending the starter layer pick up its manifest paths automatically. Plugin
IDs are unchanged, including the historical
`com.phux.demo.*` IDs used by key bindings and saved configuration.

## Moving from examples/plugins

Pause plugin actions before migrating. Updating a checkout moves code, not
plugin-local state. Old `state/` directories may remain under
`examples/plugins/continuum` and `examples/plugins/agent-tools`. Keep them:
Continuum archives, integration records, and bench targets are not disposable.

Copy each old `state/` directory to its new plugin directory, from the repo
root. This leaves the source untouched and refuses an existing destination:

```sh
python3 - examples/plugins/continuum/state plugins/continuum/state <<'PY'
import shutil, sys
shutil.copytree(sys.argv[1], sys.argv[2], symlinks=True)
PY
```

Repeat for `agent-tools` if it has state. If the destination already exists,
do not overwrite or delete either tree. Compare them first, or point the
plugin at the retained state explicitly in the environment that launches
phux (restart the server for hook changes):

| Variable | Retained data |
| --- | --- |
| `CONTINUUM_DIR` | Directory containing profile archive JSON files. |
| `AGENT_TOOLS_STATE_DIR` | Agent-tools `state/integrations` directory. |
| `AGENT_BENCH_STATE_DIR` | Agent-tools `state` directory containing bench tables. |

Configs that directly name old manifests must change `examples/plugins/`
to `plugins/`; configs extending starter need no path edit. Run
`phux config check` before reloading.

### Copies installed with plugin install

A managed copy keeps running, but its `plugins.lock` still records the old
local source. Current updates publish a new immutable, collision-safe revision
and cut config/lock pointers over together; the old tree remains intact,
including unknown user files. Known Continuum and agent-tools `state/` is
copied to persistent `PHUX_PLUGIN_STATE` without overwriting. Conflicts refuse
and name the paths; compare them before retrying. Older phux versions still
replace mutable installs: make a backup using the procedure above before
using an older updater.

In `$XDG_DATA_HOME/phux/plugins/plugins.lock` (default
`~/.local/share/phux/plugins/plugins.lock`), change only the affected
`source = "dir"` entries' `ref` paths to the corresponding absolute
`plugins/` source directories. Keep IDs, config entries, and unrelated
provenance unchanged. Then run `phux plugin update ID --json` and verify
the result. Do not reinstall over or delete an existing managed directory.
Keep retained trees until archive restoration and integration status are checked.
`phux plugin restore [ID]` selects the exact locked revision offline when its
snapshot is retained. Otherwise it requires matching source and built-content
digests and refuses unavailable/changed local or tar sources; it never uses
latest as a substitute. A v1 lock adopts a retained legacy installed snapshot
and upgrades to format 2 without claiming an unavailable original-source hash.
Unknown future locks are refused without rewriting. Mixed v1 upgrades explicitly
mark not-yet-adopted legacy entries; incomplete v2 revision evidence is never
permission to adopt a different legacy tree.

Bundled distros now use the same immutable package store and writer fence. A
single `.phux-bundled-current` selector chooses the exact snapshot containing
both `distros/` and `plugins/`; selecting a distro writes an exact immutable layer
path to config. Refresh never renames or overwrites old bundle roots: absolute
imports of running children and captured catalogs stay on the original code.
Legacy marked paths continue to work; bare distro names select the new snapshot.
Unmarked user copies keep precedence. Known state is migrated with durable
completion receipts; unknown files remain at their original paths.

Small teaching programs live in [examples](../examples/README.md). A no-op
manifest used to test the config loader lives in that crate's test fixtures;
it is not an installable plugin.
