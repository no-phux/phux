---
publish: false
---

# Manifest defaults and limits

For `phux-plugin.toml` of a [plugin](./plugins.md#manifest-fields).

- `platforms` accepts `linux`, `macos`, `windows`. Omit it to allow all; an
  empty array matches none.
- Actions default to `protocol = "legacy"`. A nonempty `capabilities` list
  requires `"stdio-v1"` and cannot repeat a capability.
- Each link handler needs at least one scheme or pattern.
- Plugin IDs and Lua script names take 1–120 ASCII letters, digits,
  underscores, hyphens or colons after trimming. Plugin IDs can also contain
  dots. Dot-only IDs and `server` (any case) are reserved.
- `command` is a nonempty array of strings; each part is trimmed and must stay
  nonempty.
- Agent `state`: `unknown` (default), `idle`, `working`, `blocked`.
  `attention`: `none`, `low`, `normal` (default), `high`.
- Pane `placement`: `overlay` (default), `split`, `tab`, `zoomed`.
- Sidebar `rows`: 1–8 (default 3). Widget `slot`: `left`, `center`, `right`
  (default); other options depend on the widget `kind`.
- An action with `"session-drop"` in its `contexts` runs when you drag a session
  header onto another reachable computer in the desktop app's sidebar. The
  `input` of its `PHUX_ACTION_CONTEXT` has `event` (`"session-drop"`),
  `source_host`, `source_local`, `source_session`, `source_session_key`,
  `target_host` and `target_local`.
- `rex_api`, if present, must be the integer `1`.
- `manifest = 2` says the package also has parts for a newer phux. This one
  loads what it knows and `phux plugin validate` lists what it leaves out.
  Without that line an unknown key refuses the plugin.
  Keep `min_phux_version` at the oldest phux the package works with, a 1.x
  version: an older phux refuses a package that asks for a newer one, whatever
  else it carries.
- A `command` at the top, [a word for `phux`](./plugins.md#a-word-for-phux), has
  at most 32 lower-case letters, digits and `-`, a letter first.
  `command_default` names the action that the word alone runs. `phux plugin
  enable`, `link` and `install` say so when another plugin has the same word.
  `phux plugin log` notes that an action started, without the words behind it.
- `[[keeps]]` names a value that the plugin keeps with a session, so that phux
  says what would be lost before the session ends: `key` is the name of the
  value, `title` what it is, such as `a board`. `line`, if present, is the name
  of another value that says in one line what is in it now. At most eight.
  A client on any computer gets those that a session has with the host method
  `host.kept` and `{"session": ID}`: the plugin, `key`, `title` and `line`.
  phux up to 2.2 knows neither this nor `command_default`.
- Lua script names share the eight-entry limit and ID namespace with
  `[[startup]]`. Paths are relative, `/`-separated `.lua` files under the plugin
  root; symlinks are refused, including intermediate directories.
