# First-party plugins

| Plugin | What it does | How to start |
| --- | --- | --- |
| [agent-tools](./agent-tools/README.md) | Launch agents and identify their panes | [Starter](../distros/starter/README.md) or built-in |
| [browser](./browser/README.md) | Show web pages and HTML as tiles | Built-in, on |
| [continuum](./continuum/README.md) | Save and restore workspace layouts | Starter or built-in |
| [agent-stats](./agent-stats/README.md) | Track completed tasks and time worked | Built-in |
| [host-stats](./host-stats/README.md) | Sample load, memory, swap and disk with a day of history | Built-in |
| [opencode-talk](./opencode-talk/README.md) | Chat with OpenCode in place of its terminal | Built-in after phux 2.2, on |
| [teleport](./teleport/README.md) | Teleport sessions, git state, and agent conversations between hosts | Built-in |
| [usage](./usage/README.md) | Check plan limits with vendors using local sign-ins | Built-in |
| [agent-panes](./agent-panes/README.md) | Show individual agents and a session overview | [Install separately](./agent-panes/README.md#turning-it-on) |
| [claude-talk](./claude-talk/README.md) | Show what you and Claude Code said in place of its terminal | [Install separately](./claude-talk/README.md#turning-it-on) |
| [nvim](./nvim/README.md) | Open Neovim splits as phux panes | `phux plugin install no-phux/phux/plugins/nvim` |

Enable a [built-in plugin](../docs/builtin-plugins.md) with `phux plugin enable NAME`.
When copying the starter bundle, keep `plugins/` beside `distros/`.
For small examples, see [Writing a plugin](../docs/plugins.md#writing-a-plugin).

## Where state lives

Hooks and actions write to `PHUX_PLUGIN_STATE` outside the package.
Use the full path supplied to a sidecar: its parent may be shared.

Direct scripts use `phux plugin state-path MANIFEST --default-for-script`
to distinguish managed installs from checkouts, even through symlinks.
Unmanaged checkouts use `<plugin>/state`. If lookup fails, check `PHUX_BIN`
before retrying. An explicit override skips lookup.

## Moving from examples/plugins

Pause plugin actions. Keep old archives, integration records and bench
targets. If you installed with `phux plugin install`, follow the
[managed instructions](#copies-installed-with-plugin-install) below.

For a checkout, copy the old `state/` directory from the repository root.
This leaves the original in place and refuses an existing destination:

```sh
python3 - examples/plugins/continuum/state plugins/continuum/state <<'PY'
import shutil, sys
shutil.copytree(sys.argv[1], sys.argv[2], symlinks=True)
PY
```

Repeat for `agent-tools` if it has state. If the destination exists, compare
the two trees before merging. To keep using the old data, set these variables
in the environment that starts phux:

| Variable | Directory |
| --- | --- |
| `CONTINUUM_DIR` | Profile archives |
| `AGENT_TOOLS_STATE_DIR` | Integration records (`state/integrations`) |
| `AGENT_BENCH_STATE_DIR` | Bench tables (`state`) |

Change explicit manifest paths from `examples/plugins/` to `plugins/`.
Keep the plugin IDs. Starter inherits the new paths automatically.
Run `phux config check` before reloading.

### Copies installed with plugin install

1. Back up both state directories before using an older updater.
2. Open `$XDG_DATA_HOME/phux/plugins/plugins.lock` (normally
   `~/.local/share/phux/plugins/plugins.lock`). For affected `source = "dir"`
   entries only, set `ref` to the absolute path of the new plugin directory.
3. Run `phux plugin update ID --json`. Verify archive restoration and
   integration status before retiring old copies. Never reinstall over an
   existing managed directory.

Updates and bundle refreshes preserve the old revision. They copy known
state without overwriting data. If files differ, compare the reported paths.
Identical copies are safe to retry. Records in `.phux-legacy-migrations/`
prevent later updates from replaying old data.

`phux plugin restore [ID]` uses the locked snapshot offline when available.
Otherwise the source and build must match the recorded digests. Restore
fails if it can't verify the revision.
