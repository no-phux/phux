---
group: customize
order: 1
nav: Bind keys
---

# Key bindings

Run `phux config keys` to check which keys are taken. In your
[config file](./config.md), bind `C-a v` to split and `C-a r` to reload.
Merge these entries into existing tables if you already have them.

```toml
[keybindings.prefix-table]
"v" = { action = "split-pane", direction = "vertical" }
"r" = "reload-config"

[keybindings.global]
"M-Enter" = "toggle-zoom"
```

Run `phux config check && phux config reload`, then try `C-a v`.
See [defaults](./reference/keys.md) and [actions](./reference/actions.md).

## Tables

| Table | Fires |
| --- | --- |
| `[keybindings.prefix-table]` | After the prefix (<kbd>C-a</kbd>). `"z"` is <kbd>C-a</kbd> <kbd>z</kbd>. |
| `[keybindings.global]` | On its own. phux ships none. |
| `[keybindings.modes.<name>]` | On its own, while that [key mode](#key-modes) is on. |

A value is an action name, or an inline table with the action and its
arguments. A plugin's action is `plugin-action`:

```toml
[keybindings.prefix-table]
"R" = { action = "resize-pane", direction = "right", amount = 10 }
"g" = { action = "popup", command = "lazygit" }
"Y" = { action = "plugin-action", plugin = "example.pane-tools", id = "summarize" }
```

After the prefix, an unbound key goes to the program in the pane, and the
prefix pressed twice sends one literal prefix. **A global binding takes the
key away from every program**, so pick keys your programs don't use.

Hesitate after the prefix and a popup lists every key you can press next
(`which-key`, `which-key-delay-ms`). <kbd>C-a</kbd> <kbd>Space</kbd> opens the
command palette, which runs any action and shows its key.

## Writing keys

Zero or more modifiers then one key, joined by `-`: `C-` Ctrl, `M-` or `A-`
Alt, `S-` Shift, `D-` Super (Cmd on a Mac). `C-M-x` is Ctrl+Alt+X. Modifiers
are uppercase; `Ctrl-a` is not a key. A terminal reports `D-` keys only when
it speaks the kitty keyboard protocol and does not keep the key for itself.

The key is a character (`a`, `7`, `[`) or a case-sensitive name: `Tab`,
`BackTab`, `Enter`, `Esc`, `Space`, `Backspace`, `Delete`, `Insert`, arrows
(`Up` ...), `Home`, `End`, `PageUp`, `PageDown`, `F1` to `F24`.

A key names the physical key, not the character it types. A capital letter
means Shift (`"X"` is `"S-x"`), and punctuation assumes a US layout (`"|"` is
`"S-\\"`); on another layout write `S-` explicitly. In TOML, quote `'"'` and
`"\\"`.

A space-separated key is a **sequence**: `"t s"` in the prefix table is
<kbd>C-a</kbd> <kbd>t</kbd> <kbd>s</kbd>. A key either runs an action or
starts a sequence, never both, so the first key must be free: unbind the
shipped `"g"` before binding `"g s"`.

## Replacing and removing

Bind a key to replace what it does; no unbind first. Your binding replaces
the shipped one whole, whatever spelling either uses (`"S-x"` replaces the
shipped `"X"`). Two spellings of one key in the same file are an error.

`"none"` removes a binding, shipped or plugin, and gives the key back to the
program:

```toml
[keybindings.prefix-table]
"x" = "none"
```

A removed key stays removed even when a plugin's manifest `keys` names it.

To build a keymap from nothing, set `defaults = false` under `[keybindings]`.
Only your files' bindings apply, in every table and mode. The shipped
`command-palette` keys stay as the way out until you bind `command-palette`
yourself.

## Changing the prefix

```toml
[keybindings]
prefix = "C-b"
```

Every prefix-table key moves with it. A global binding on the prefix key can
never fire, so phux drops it and `phux config check` reports it.

## Key modes

A key mode makes a set of keys work without the prefix until you leave it.
The shipped resize mode (<kbd>C-a</kbd> <kbd>R</kbd>) is one. The status bar
shows the active mode's name.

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

- `exit-mode` leaves; so does <kbd>Esc</kbd> unless the mode binds it.
  `once = true` on `enter-mode` leaves after one key.
- A key the mode doesn't bind behaves as outside the mode, unless the mode is
  `exclusive`, which ignores it so nothing types into the pane.
- One mode at a time. Mode tables layer like the others: `"none"` removes a
  key from that mode only.

### Copy-mode keys

Press the prefix, then `[`. These are the terminal UI defaults.

| Keys | Effect |
| --- | --- |
| `h` `j` `k` `l` or arrows | Move left, down, up, right. Shift+arrow extends the selection. |
| `0` `^` `$` | Row start, first nonblank, row end |
| `w` `b` `e` | Next word, previous word, word end within the row |
| `H` `M` `L` | Top, middle, bottom visible row |
| `g` `G` | Oldest, newest line |
| `C-y` `C-e`, `C-u` `C-d`, `C-b` `C-f` | Scroll up or down one line, half a page or a page. PageUp and PageDown also scroll a page. |
| `/` `?` | Search toward newer or older output. Enter submits (empty repeats the last search); Esc cancels. |
| `n` `N` | Repeat the search in the same or opposite direction |
| `v` `V` `C-v` | Toggle character, line or rectangle selection. Tab cycles those modes. |
| `iw` `aw` `ip` `ap` | While selecting, choose inside or around a word or paragraph. Paragraphs use visible rows. |
| `%` | Match the first bracket at or after the cursor within the visible rows |
| `y` `Y` | Copy the selection (otherwise the current word) or the logical line, respectively |
| Enter, `A`, `]` | Copy the selection, all text or command output and leave |
| Esc, `q` | Esc clears a selection first, then exits. `q` exits immediately. |

By default `y` and `Y` exit. Set `copy-mode-stay = true` under
`[keybindings]` to clear the selection and stay instead. In the `copy-mode`
table, `copy-mode-key` maps a chord to a built-in key and `clear-selection`
drops the selection:

```toml
[keybindings.modes.copy-mode]
"C-n" = { action = "copy-mode-key", key = "j" }
"C-p" = { action = "copy-mode-key", key = "k" }
"M-w" = { action = "copy-mode-key", key = "y" }
"C-g" = "clear-selection"
```

Built-in keys you don't rebind keep working. While you type a search, keys
are text.

<a id="rune-shortcuts"></a>

## Desktop app shortcuts

The [shortcut table](./reference/app-keys.md) includes commands hidden from
the palette. `copy-config` and `galaxy` appear there only in developer mode.
Quick Look, Manage Permissions and Toggle Full Screen are listed on macOS.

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

Modifiers are `cmd` (Super off macOS), `ctrl`, `alt`, and `shift`. Command
names are listed with every default key in
[Desktop app shortcuts](./reference/app-keys.md) (`split-right`, `next-tab`,
`tab-1`, `palette`, `settings`, ...); an unknown name is reported as
`no command named NAME`. The pane and host commands also answer to the
words they are titled with: `close-pane`, `next-pane`, `previous-pane`,
`next-pane-in-session`, `previous-pane-in-session` and `hosts`.

On macOS ⌘N is `new-window` and ⌘⇧N `new-session`, as in other Mac apps.
To keep ⌘N for sessions, bind `"cmd+n" = "new-session"`.

<a id="rune-sequences-and-modes"></a>

### Desktop app sequences and modes

A key holding `>` is a sequence, tmux's prefix in the desktop app: press
the keys one after another. Each key is a chord, or a plain key as the TUI
writes one (`v`, `%`, `V` for Shift-V). Hesitate after the first key for
`[rune] which-key-delay-ms` (400 when unset) and a panel lists the keys
that can follow.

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

- A sequence never eats a key it does not bind: a key that does not
  continue it ends the sequence and goes on as typed, to the terminal or
  a chord. <kbd>Esc</kbd> only ends it.
- `enter-mode:NAME` turns on `[rune.keys.modes.NAME]`, and the panel names
  it while it is on. `exit-mode`, or <kbd>Esc</kbd> unless the mode binds
  it, turns it off. A key the mode does not bind acts as outside the mode.
- `resize-left`, `resize-right`, `resize-up` and `resize-down` move the
  focused pane's nearest divider a step, as an arrow on a focused divider
  does.
- The palette and Keyboard Shortcuts list a sequence with its keys apart:
  `ctrl+b>v` shows as ⌃B V on macOS and Ctrl+B V elsewhere.

## Inspecting and debugging

`phux config keys [ACTION]` prints every binding in effect, merged exactly as
the TUI merges them, with its source (`defaults`, the file and line that
set it, such as `config.toml:12`, or `plugin <id>`; `--json` reports the
file name alone). Bindings phux would skip are listed as warnings.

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
| `unknown key name` | Use the syntax in [Writing keys](#writing-keys). |
| `unknown action` | Take the suggested name, or see [Actions](./reference/actions.md). |
| `ambiguous prefix` on a sequence | One key both runs an action and starts a sequence; remove one. |
| `ambiguous prefix` on a plain key | Two spellings of one key in a file; keep one. |
| `ambiguous prefix` in `global` | A global binding on the prefix key; move it. |

At attach a bad binding disables only itself; `phux config reload` refuses
the whole file and keeps your current bindings. A plugin key loses to yours
on the same key.
