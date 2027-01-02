---
group: customize
order: 8.5
---

# Lua API

What a [Lua](./lua.md) file, script or plugin can call and hear.

## Signatures

Use `phux lua types` for the type definitions, including callback arguments
and request and response records. Below, `?` marks an optional argument or a
nullable result. Call functions with a dot; methods whose first argument is
`self` take a colon, such as `timer:cancel()`. `Rex.Args` is a string-keyed
table.

`rex.match.uuid`, `rex.match.id`, `rex.match.name` and `rex.match.any` are
callable matchers that accept a table with an optional `prefix`. Scripts also
expose `rex.args`, optional `rex.session_id` and `rex.block_id`, and the five
functions from `rex.wait` through `rex.every` below.

| Function | Lua type |
| --- | --- |
| `rex.match.under` | `fun(dir: string): Rex.Matcher` |
| `rex.json.encode` | `fun(value: any, options?: { indent?: boolean }): string?, string?` |
| `rex.json.decode` | `fun(text: string): any, string?` |
| `rex.client.queue` | `fun(action: string, args?: Rex.Args)` |
| `rex.layout.block` | `fun(spec: Rex.Args): Rex.LayoutNode` |
| `rex.layout.horizontal` | `fun(ratio: number, before: Rex.LayoutNode, after: Rex.LayoutNode): Rex.LayoutNode` |
| `rex.layout.vertical` | `fun(ratio: number, before: Rex.LayoutNode, after: Rex.LayoutNode): Rex.LayoutNode` |
| `rex.ui.input` | `fun(spec: Rex.Prompt): string?, string?, string?` |
| `rex.ui.pick` | `fun(spec: Rex.Pick): string\|string[]\|{ text: string }\|nil, string?, string?` |
| `process.wait` | `fun(self: Rex.Process, seconds?: number): Rex.ExecResult?, string?` |
| `process.write` | `fun(self: Rex.Process, data: string): boolean?, string?` |
| `process.close_stdin` | `fun(self: Rex.Process)` |
| `process.kill` | `fun(self: Rex.Process, signal?: string\|integer): boolean` |
| `process.running` | `fun(self: Rex.Process): boolean` |
| `rex.exec` | `fun(argv: (string\|number)[], options?: Rex.ExecOptions): Rex.ExecResult?, string?` |
| `rex.exec.start` | `fun(argv: (string\|number)[], options?: Rex.ExecStartOptions): Rex.Process?, string?` |
| `timer.cancel` | `fun(self: Rex.Timer)` |
| `timer.active` | `fun(self: Rex.Timer): boolean` |
| `rex.block.call` | `fun(creator: string, method: string, args?: Rex.Args): any, string?` |
| `rex.call` | `fun(method: string, args?: Rex.Args): any, string?` |
| `rex.action` | `fun(spec: Rex.Action)` |
| `rex.invoke` | `fun(action: string, args?: Rex.Args): any, string?` |
| `rex.bind` | `fun(key: string, target: Rex.KeyTarget, args?: any)` |
| `rex.unbind` | `fun(key: string\|Rex.Binding\|{ mode: string }, target?: Rex.KeyTarget): integer` |
| `rex.bindings` | `fun(filter?: Rex.BindingFilter): Rex.Binding[]` |
| `rex.mode` | `fun(name: string, options?: { exclusive?: boolean })` |
| `rex.modes` | `fun(): Rex.Mode[]` |
| `rex.servers` | `fun(): string[]` |
| `rex.server` | `fun(label: string): Rex.Remote` |
| `rex.set` | `fun(key: string, value: any)` |
| `rex.host` | `fun(spec: Rex.HostSpec)` |
| `rex.log` | `fun(level_or_message: any, message?: any)` |
| `rex.on` | `fun(event: string, handler: Rex.EventHandler)` |
| `rex.wait` | `fun(event: string, filter_or_seconds?: Rex.WaitFilter\|number, seconds?: number): Rex.Args?, Rex.Context\|string` |
| `rex.sleep` | `fun(seconds: number)` |
| `rex.stop` | `fun(code?: integer)` |
| `rex.after` | `fun(seconds: number, callback: fun(ctx: Rex.Context)): Rex.Timer` |
| `rex.every` | `fun(seconds: number, callback: fun(ctx: Rex.Context)): Rex.Timer` |

## Prompt records

`input` and `pick` require `title`. Optional strings: `placeholder`, `value`,
`confirm`. `timeout` is seconds in (0, 3600], default 300. No answer returns
`nil, reason` and optional detail.

`pick` requires `items`: up to 2000 unique IDs indexed from 1 without gaps.
Supply strings or tables with `id`, optional `title` (defaults to ID),
`subtitle`, `detail`, `selected` (false) and `icon`. Known icons: `document`,
`folder`, `branch`, `terminal`, `code`, `server`, `database`, `package`,
`globe`, `link`, `person`, `tag`, `clock`, `star`, `gear`, `plus`. By default
`pick` returns one ID. Set `multiple` for an ID list or `allow_other` for
unmatched `{text = ...}`; both default off and conflict.

## Server and client methods

`rex.call("session.list")` and `rex.session.list()` address the same
method. `rex.server(label)` returns a remote with `call`, `session`
and `block.call`. The local session and block helpers fill missing IDs
from context when available. Pass IDs explicitly on remote calls.

| Prefix | Method suffixes |
| --- | --- |
| `server.` | `status`, `version` |
| `client.` | `list`, `set_label` |
| `target.` | `resolve` |
| `block.` | `close` |
| `session.` | `list`, `view`, `attach`, `detach`, `list_blocks`, `describe_block`, `create`, `destroy`, `set_label`, `set_block_label`, `set_window_label`, `close_window`, `new_window`, `new_split`, `new_block`, `swap_blocks`, `move_block`, `resize_pane` |
| `com.superlogical.terminal.` | `write`, `format`, `process`, `pwd`, `title`, `size`, `list_dir`, `program_status` |
| `client.` (requires a client) | `undo_close` |
| `session.` (requires a client) | `focus_block`, `focus_direction`, `focus_next_pane`, `focus_previous_pane`, `focus_window`, `focus_next_window`, `focus_previous_window`, `zoom_block`, `new_layer`, `float_block`, `close_layer`, `resize_layer`, `raise_layer`, `lower_layer`, `set_layer_state` |

The client decides which view operations it implements. `program_status`
returns an empty `records` list, except [with the server in Blood](#with-the-server-in-blood).
For status reporting see [OSC 7501](./program-protocol.md).

Scripts reach blocks of every kind:

- Each block in `session.view` and `session.list_blocks` has a `kind`, such as
  `phux.terminal/shell`: who makes it, and as what.
- A layout takes the same in `flavor`. Its `options` go to that creator.
- `block.call` runs any method that a block's creator declares. Pass
  `block_id`, `method`, `format` and `args`; the answer has `format` and
  `result`. A call that cannot be undone is refused.

In a plugin, `block.call` and the flavors of other creators need every
[grant](./plugins.md#lua-script-grants): phux cannot tell what they reach.

The server also keeps values for scripts, as text of at most 64 KiB:

| Method | Arguments | Result |
| --- | --- | --- |
| `phux.data.get` | `key` | `key`, `value`, `revision`. Without a value, `revision` is 0. |
| `phux.data.list` | `prefix?` | `values`, each like the result of `get` |
| `phux.data.set` | `key`, `value?`, `revision?` | Nothing. A table is kept as JSON. Without `value`, the key is removed. |

- A value belongs to the server, or to the `session_id`, `window_id` or
  `block_id` you pass, and is removed with it.
- Pass the `revision` you read to `phux.data.set` to have it refused with
  `conflict` when the value changed since. Zero means that no value is there.
- A plugin's keys begin with its ID and a slash, such as `acme.notes/open`. A
  plugin without every grant can use no others.

## Script events

For `rex.on(name, function(ctx, event) ... end)` and `rex.wait`, `ctx.origin`
is `"event"`. `session_id` and `block_id` are optional; `client_id` and
`server` are nil. Session creation and destruction bypass session filters.
Server [config hooks](./reference/hooks.md) use separate names and keys.

| Event | Payload fields |
| --- | --- |
| `session_created` | `session.session_id`, `session.label` |
| `session_destroyed` | `session_id` |
| `session_label_changed` | `label` |
| `session_view_changed` | `revision` (zero if unknown) |
| `window_created`, `window_label_changed` | `window_id`, `label` |
| `window_closed` | `window_id` |
| `block_created`, `block_closed` | `block_id` |
| `terminal.title_changed`, `terminal.pwd_changed` | `title` or `pwd`, respectively |
| `terminal.process_changed` | `foreground.name`. The first name sets a baseline. Only a different name triggers the event. |
| `terminal.child_exited` | `exit_code`, plus `error` for nonzero status. Sent before `block_closed` when status is known. |
| `terminal.bell` | No additional fields |

`phux.data_changed` has the `key` and `revision` of a value
that was set, or revision zero when it was removed; read the value to see it.
Without a `key`, phux cannot tell which values changed, so read yours again.

A program that rings often is heard once a second there. An event
that another creator declares arrives as `CREATOR.EVENT` with its JSON fields.
After an [upgrade](./reference/cli.md#phux-upgrade), a plugin's script starts
again: it hears what happens from then on, and not what happened in between.

Register handlers at load time. `rex.on` dispatches exact names in registration
order. Successful `session.attach` and `session.detach` update a session filter.

`rex.wait(name, seconds)` returns `event, ctx` or `nil, "timeout"`.
Omit seconds to wait indefinitely; zero or less times out immediately.
Use `rex.wait(name, filter, seconds)` to narrow the match:

- A table requires equality for every listed field. When the payload
  omits `session_id` or `block_id`, matching uses the context ID.
- A function receives `(event, ctx)` and must return Boolean `true`.
  The argument order is reversed from an `on` handler.

```lua
local event, ctx = rex.wait("terminal.title_changed", {title = "ready"}, 5)
if not event then return ctx end  -- "timeout"
return ctx.block_id
```

## With the server in Blood

A phux whose server and command line are in Blood has more of Rex's API. Any
other answers these methods with `unsupported` and never sends these events.
Results and payloads have the fields that Rex gives them.

| Prefix | Method suffixes |
| --- | --- |
| `com.superlogical.terminal.` | `program_status`, `program_resume_records`, `ports`, `modes`, `input_mode`, `clear`, `reset`, `resize` |
| `session.` | `move_window`, `transfer_window`, `move`, `detach_block`, `list_clients`, `attach_all`, `disown_block` |
| `session.` layers | `new_layer`, `float_block`, `close_layer`, `resize_layer`, `raise_layer`, `lower_layer`, `set_layer_state` |
| `session.` focus | `focus_block`, `focus_window`, `focus_direction`, `focus_next_pane`, `focus_previous_pane`, `focus_next_window`, `focus_previous_window` |
| Others | `block.method`, `block.event` (`paste`, and a `key` with its `text`), `target.complete`, `server.whoami`, `server.config_reload`, `block_creator.list` |

| Event | Payload fields |
| --- | --- |
| `terminal.program_status_changed` | `id` (empty for the root), `record`, `reason` |
| `terminal.program_status_removed` | `ids`, `reason`: `clear`, `prompt`, `reset` or `child_exited` |
| `terminal.progress_report` | `state`, `progress`, from OSC 9;4 |
| `terminal.desktop_notification` | `title`, `body` |
| `terminal.ports_changed` | as `ports` returns it. phux looks every two seconds while a script listens for it. |
| `client_connected`, `client_disconnected`, `client_joined`, `client_left` | `client_id` |
| `active_window_changed` | `window_id` |

- **Focus.** Each client keeps its own. A script's focus call asks every client
  that shows the session, and fails with `needs_client` when none does. While
  someone types in a client, and for 1.5 seconds after, it fails with `busy`.
- **A server that goes away.** A script stays through an upgrade, under the
  label it set. Once no server has answered for ten seconds, `rex.wait` raises
  `server went away`, and a script with handlers ends with code 1.
- **Layers.** A script's layer has one block. The block runs whether or not
  anybody looks. A client shows it alone and not drawn over the window. What a
  client's own `init.lua` opens with the focus stays that client's popup.
- **Splits.** `session.new_split` takes the split of a whole window as its
  anchor, and puts the block along that side. A split within another is refused.
- **Ownership.** Nobody owns a block in phux: its size follows who looks at it.
  `session.disown_block` has nothing to do, and `session.own_block` is refused.

Still missing: `session.zoom_block` and `client.undo_close` from a script,
`client.perform`, uploads and downloads, `data.connect`, and Rex's own
`hosts.*`, pairing and Tailscale methods. Rex's apps can't connect to phux.

## Script timers

`rex.after` schedules one callback; `rex.every` repeats it. Use nonnegative
seconds; a repeating interval must stay positive after rounding to the clock
duration. A script may have 1024 timers at once; scheduling a 1025th stops the
script with code 1.

```lua
local timer = rex.after(5, function(ctx) rex.stop(1) end)
if timer:active() then timer:cancel() end
```
