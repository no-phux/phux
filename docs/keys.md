---
group: customize
order: 1
nav: Bind keys
---

# Key bindings

`phux config keys` shows each binding and where it came from.

In your [config file](./config.md), bind `C-a v` to split and `C-a r` to reload:

```toml
[keybindings.prefix-table]
"v" = { action = "split-pane", direction = "vertical" }
"r" = "reload-config"

[keybindings.global]
"M-Enter" = "toggle-zoom"
```

Run `phux config check && phux config reload`, then try `C-a v`. See
[defaults](./reference/keys.md) and [actions](./reference/actions.md).

## Tables

| Table | Fires |
| --- | --- |
| `[keybindings.prefix-table]` | After the prefix (<kbd>C-a</kbd>). `"z"` is <kbd>C-a</kbd> <kbd>z</kbd>. |
| `[keybindings.global]` | On its own. phux ships none. |
| `[keybindings.modes.<name>]` | On its own, while that [key mode](#key-modes) is on. |

A value is an action name or an inline table with its arguments:

```toml
[keybindings.prefix-table]
"R" = { action = "resize-pane", direction = "right", amount = 10 }
"g" = { action = "popup", command = "lazygit" }
"Y" = { action = "plugin-action", plugin = "example.pane-tools", id = "summarize" }
```

An unbound prefix key goes to the pane; the prefix twice sends one literal
prefix. A global binding takes the key from every program. Hesitating after
the prefix shows what can follow (`which-key`, `which-key-delay-ms`).
<kbd>C-a</kbd> <kbd>Space</kbd> opens the command palette, which also shows
each action's key.

## Writing keys

Zero or more uppercase modifiers then one key, joined by `-`: `C-` Ctrl,
`M-` or `A-` Alt, `S-` Shift, `D-` Super (Cmd on macOS). `Ctrl-a` is not a
key; `D-` is reported only under the kitty keyboard protocol when the
terminal does not keep the key.

The key is a character (`a`, `7`, `[`) or case-sensitive name: `Tab`,
`BackTab`, `Enter`, `Esc`, `Space`, `Backspace`, `Delete`, `Insert`, arrows
(`Up` ...), `Home`, `End`, `PageUp`, `PageDown`, `F1` to `F24`.

A key names the physical key: `"X"` is `"S-x"`, and punctuation assumes a US
layout (`"|"` is `"S-\\"`); elsewhere write `S-`. In TOML, quote `'"'` and
`"\\"`.

A space-separated key is a **sequence**: `"t s"` is <kbd>C-a</kbd>
<kbd>t</kbd> <kbd>s</kbd>. A key either runs an action or starts a sequence,
never both, so its first key must be free: unbind the shipped `"g"` before
binding `"g s"`.

## Replacing and removing

Binding replaces the shipped or plugin binding whole, whatever spelling
(`"S-x"` replaces `"X"`). Two spellings of one key in a file are an error.

`"none"` removes a binding and returns the key to the program; it stays
removed even if a plugin manifest `keys` names it:

```toml
[keybindings.prefix-table]
"x" = "none"
```

`defaults = false` under `[keybindings]` starts from an empty keymap: only
your files apply, in every table and mode. Shipped `command-palette` keys
stay until you bind `command-palette` yourself.

## Changing the prefix

```toml
[keybindings]
prefix = "C-b"
```

Prefix-table keys move with it. A global binding on the prefix key can never
fire; phux drops it and `phux config check` reports it.

## Key modes

A key mode makes keys work without the prefix until you leave. The shipped
resize mode (<kbd>C-a</kbd> <kbd>R</kbd>) is one; the status bar shows its
name.

```toml
[keybindings.prefix-table]
"v" = { action = "enter-mode", name = "views" }

[keybindings.modes.views]
"n" = "next-tab"
"p" = "previous-tab"
"q" = "exit-mode"

[keybindings.mode-options.views]
exclusive = true
```

- `exit-mode` leaves, as does <kbd>Esc</kbd> unless the mode binds it.
  `once = true` on `enter-mode` leaves after one key.
- An unbound key acts as outside the mode, unless `exclusive` swallows it
  so nothing types into the pane.
- One mode at a time. Mode tables layer like the rest; `"none"` removes from
  that mode only.
- A mode is one client's own. It stays on over a config reload that still has
  it, another session and a server upgrade; a new attach starts without one.

### Copy-mode keys

Press the prefix, then `[`. These are the terminal UI defaults. The prefix
works here too; going to another pane or tab, or into a key mode, leaves copy
mode.

| Keys | Effect |
| --- | --- |
| `h` `j` `k` `l` or arrows | Move; Shift+arrow extends selection |
| `0` `^` `$` | Row start, first nonblank, row end |
| `w` `b` `e` | Next word, previous word, word end in the row |
| `H` `M` `L` | Top, middle, bottom visible row |
| `g` `G` | Oldest, newest line |
| `C-y` `C-e`, `C-u` `C-d`, `C-b` `C-f` | Scroll by line, half page, page. PageUp and PageDown also page. |
| `/` `?` | Search newer or older output. Enter submits (empty repeats); Esc closes the search line. |
| `n` `N` | Repeat search same or opposite direction |
| `v` `V` `C-v` | Toggle character, line or rectangle selection; Tab cycles them |
| `iw` `aw` `ip` `ap` | While selecting, inside or around a word or paragraph (visible rows) |
| `%` | First matching bracket at or after cursor in visible rows |
| `y` `Y` | Copy selection (else current word) or logical line |
| Enter, `A`, `]` | Copy selection, all text, or command output, and leave |
| Esc, `q` | Esc clears selection first; `q` exits immediately |

`y` and `Y` exit by default; set `copy-mode-stay = true` under
`[keybindings]` to clear selection and stay. In the `copy-mode` table,
`copy-mode-key` maps a chord to a built-in key and `clear-selection` drops
selection. The desktop app uses both too:

```toml
[keybindings.modes.copy-mode]
"C-n" = { action = "copy-mode-key", key = "j" }
"C-p" = { action = "copy-mode-key", key = "k" }
"M-w" = { action = "copy-mode-key", key = "y" }
"C-g" = "clear-selection"
```

Unrebound built-ins keep working; while typing a search, keys are text. A
chord bound here wins over the prefix.

<a id="rune-shortcuts"></a>

### Message keys

A pane that talks with you, such as a chat, has a line at its end. These work
there in the terminal, the app and the browser:

| Keys | Do |
| --- | --- |
| <kbd>S-Left</kbd>, <kbd>S-Right</kbd>, <kbd>S-Home</kbd>, <kbd>S-End</kbd> | Select. A drag does too, two clicks take a word and three take all. |
| <kbd>C-Left</kbd>, <kbd>C-Right</kbd> or with <kbd>M-</kbd> | Go by words, and select with <kbd>S-</kbd>. |
| <kbd>C-c</kbd>, <kbd>C-x</kbd> | Copy or cut what is selected. |
| <kbd>C-z</kbd> | Undo. In a terminal also <kbd>C-_</kbd>. |
| <kbd>C-y</kbd>, <kbd>C-S-z</kbd> | Redo. |

On a Mac the app takes <kbd>Cmd</kbd> for the last three, and in the app on Linux
<kbd>C-S-z</kbd> undoes. The Emacs keys of a shell work as well.

### Click in a command line

Hold <kbd>Alt</kbd> (<kbd>Option</kbd> on a Mac) and click in the command you
are typing: the shell's cursor goes there, as phux sends it the arrow keys. It
works over wrapped rows, in the terminal and in the app. The shell must mark
where its input starts: see [Shell
integration](./program-sequences.md#shell-integration-osc-133). A click
anywhere else sends no keys, and dragging with <kbd>Alt</kbd> selects a block.

## Desktop app shortcuts

The desktop app has its own chords in `[rune.keys]`, separate from
`[keybindings]`. The value is a command, or `"none"` to take a built-in
chord away:

```toml
[rune]
key-defaults = true   # false: only your chords, plus palette and Settings until you bind them

[rune.keys]
"cmd+shift+d" = "split-right"
"ctrl+alt+left" = "previous-tab"
"cmd+d" = "none"
```

Modifiers are `cmd` (Super off macOS), `ctrl`, `alt`, and `shift`. An
unknown name reports
`no command named NAME`. Pane and host commands also answer to their titled
words: `close-pane`, `next-pane`, `previous-pane`, `next-pane-in-session`,
`previous-pane-in-session` and `hosts`.

On macOS ⌘N is `new-window` and ⌘⇧N `new-session`; bind
`"cmd+n" = "new-session"` to keep ⌘N for sessions.

<a id="rune-sequences-and-modes"></a>

### Desktop app sequences and modes

A key holding `>` is a sequence, tmux's prefix in the desktop app: press keys
one after another. Each is a chord, or a plain key as the TUI writes it (`v`,
`%`, `V` for Shift-V). Hesitate after the first for
`[rune] which-key-delay-ms` (400 when unset) and a panel lists what can
follow.

```toml
[rune]
which-key-delay-ms = 400

[rune.keys]
"ctrl+b>v" = "split-right"
"ctrl+b>%" = "split-down"
"ctrl+b>r" = "enter-mode:resize"

# Plain keys that act while the mode is on, no ctrl+b first.
[rune.keys.modes.resize]
left = "resize-left"
right = "resize-right"
up = "resize-up"
down = "resize-down"
enter = "exit-mode"
```

- A key that does not continue a sequence ends it and goes on as typed, to
  the terminal or a chord. <kbd>Esc</kbd> only ends it.
- `enter-mode:NAME` turns on `[rune.keys.modes.NAME]`; the panel names it
  while on. `exit-mode`, or <kbd>Esc</kbd> unless the mode binds it, turns it
  off. An unbound mode key acts as outside the mode.
- `resize-left`, `resize-right`, `resize-up` and `resize-down` move the
  focused pane's nearest divider a step, as an arrow on a divider does.
- The palette and Keyboard Shortcuts show sequence keys apart: `ctrl+b>v` is
  ⌃B V on macOS, Ctrl+B V elsewhere.

## Inspecting and debugging

`phux config keys [ACTION]` prints every binding in effect, merged exactly
as the terminal UI merges them, with its source (`defaults`, `file:line` such
as `config.toml:12`, or `plugin <id>`; `--json` gives the file name alone).
Skipped bindings appear as warnings.

```text
$ phux config keys split-pane
Prefix:  C-a (defaults)

KEY    ACTION      ARGS                  SOURCE
C-a "  split-pane  direction=horizontal  defaults
C-a %  split-pane  direction=vertical    defaults
```

`phux config check` reports the same problems with key paths:

| Finding | Fix |
| --- | --- |
| `unknown key name` | Use [Writing keys](#writing-keys) syntax. |
| `unknown action` | Take the suggestion or see [Actions](./reference/actions.md). |
| `ambiguous prefix` on a sequence | A key both runs an action and starts a sequence; remove one. |
| `ambiguous prefix` on a plain key | Two spellings of one key in a file; keep one. |
| `ambiguous prefix` in `global` | A global binding on the prefix key; move it. |

At attach a bad binding disables only itself; `phux config reload` refuses
the whole file and keeps your current bindings. A plugin key loses to yours
on the same key.
