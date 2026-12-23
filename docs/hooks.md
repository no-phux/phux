---
group: customize
order: 4
nav: Run event hooks
---

# Hooks

Add a hook to `config.toml` to react to a pane exit, a client attaching or
an agent changing state.

Check the [event reference](./reference/hooks.md)
before writing a filter; run `phux config check` and `phux config reload`
after editing.

```toml
# A clean exit: do nothing.
[[hooks.pane-exit]]
when   = { exit-code = 0 }
action = "noop"

# Any other exit: alert.
[[hooks.pane-exit]]
when   = { exit-code = "*" }
action = { kind = "run", command = "notify-send \"pane exited with $PHUX_EXIT_CODE\"" }
```

## Applying a change

The server reads hooks at startup and on reload; changes apply to new events
once adopted. `worktree-created` is the exception: the CLI fires it and
reads your file each time. For a temporary listener without a config change,
use [`phux on`](./scripting.md#running-a-command-when-an-event-happens).

## Matching

Each `[[hooks.<event>]]` entry has a `when` and an `action`. Entries for one
event run in order, and **the first match wins**, consuming the event even
if its action does nothing. Put specific entries first; `"noop"` stops later
ones on purpose. The [event reference](./reference/hooks.md) lists each
event's context keys.

```toml
[[hooks.agent-state-changed]]
when   = { agent-kind-startswith = "claude", to = "blocked" }
action = { kind = "run", command = ["say", "Claude needs you"] }
```

Every `when` key must hold: `"*"` matches anything (even absent), keys
ending in `-startswith` match a prefix, and others are exact, with TOML
scalars compared as strings. Omit `when` to match every firing. A string
`command` runs via `/bin/sh -c`, an array directly.

Context keys arrive as `PHUX_<KEY>` (`exit-code` is `PHUX_EXIT_CODE`), plus
`PHUX_EVENT` and `PHUX_SOCKET`, so a plain `phux` in the hook talks to the
firing server. `PHUX_TERMINAL_ID` is the pane the event is about: name it
(`@$PHUX_TERMINAL_ID`) to act on it. A hook does not run in that pane, so its
mail is not [signed as it](./agent-reference.md#which-pane-is-yours).

At most 8 hooks run at once, each killed after 30 seconds; faster events are
dropped. [Plugin](./plugins.md) event hooks all run; first-match-wins is for
your file only.

## Debugging

`phux config check` catches a hook that would silently do nothing: an
unknown event, a `when` key the event never has, or an action other than
`run` or `noop`.

```text
hooks.pane-exit[0].when.exitcode: unknown name: unknown when key `exitcode`: this clause can never match; `pane-exit` context keys are exit-code, terminal-id (did you mean `exit-code`?)
```

`phux plugin log` shows recent runs as `hooks.<event>[<index>]` with exit
status and duration; `--failed` shows only failures and their output tail. A
missing hook means the server hasn't reloaded, or an earlier entry matched.
