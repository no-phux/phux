# Default key bindings

Every key phux binds out of the box.

<!--
GENERATED FILE - do not edit. A unit test byte-compares this page
against `phux gen-reference-docs` output and fails on any drift, so
hand edits do not survive. Regenerate with `just docs-gen`.
-->

Press the prefix, <kbd>C-a</kbd>, then one of the keys below. Hesitate after the prefix and phux shows this same list in a popup. Every key can be rebound or unbound in `[keybindings.prefix-table]`; see [Key bindings](../keys.md). `phux config keys` prints the bindings in effect, your changes included.

A capital letter means Shift: <kbd>X</kbd> is <kbd>Shift</kbd>+<kbd>x</kbd>. Where two keys share a row, either one works.

## Pane

| Keys | Does | Action |
|---|---|---|
| <kbd>"</kbd> <kbd>-</kbd> | Split below | `split-pane` |
| <kbd>%</kbd> <kbd>\|</kbd> | Split right | `split-pane` |
| <kbd>x</kbd> | Kill pane… | `kill-pane` |
| <kbd>h</kbd> <kbd>j</kbd> <kbd>k</kbd> <kbd>l</kbd> | Focus left, down, up, right | `focus-direction` |
| <kbd>H</kbd> <kbd>J</kbd> <kbd>K</kbd> <kbd>L</kbd> | Resize left, down, up, right | `resize-pane` |
| <kbd>o</kbd> | Next pane | `next-pane` |
| <kbd>;</kbd> | Previous pane | `previous-pane` |
| <kbd>=</kbd> | Last pane | `last-pane` |
| <kbd>i</kbd> | Show pane numbers | `display-panes` |
| <kbd>}</kbd> | Next split tab | `next-split-tab` |
| <kbd>{</kbd> | Previous split tab | `previous-split-tab` |
| <kbd>z</kbd> | Zoom pane | `toggle-zoom` |
| <kbd>[</kbd> | Copy mode | `copy-mode` |
| <kbd>F</kbd> | Insert path… | `find-path` |
| <kbd>W</kbd> | Take the wheel | `take-input` |
| <kbd>g</kbd> | Give back the wheel | `give-input` |
| <kbd>f</kbd> | Freeze pane | `signal-terminal` |
| <kbd>u</kbd> | Resume pane | `signal-terminal` |
| <kbd>q</kbd> | Next waiting pane | `next-attention` |
| <kbd>v</kbd> | Next unseen pane | `next-unseen` |
| <kbd>Q</kbd> | Back where you were | `return-from-attention` |
| <kbd>U</kbd> | Copy a link… | `url-picker` |
| <kbd>V</kbd> | Mark pane as unread | `mark-unseen` |
| <kbd>y</kbd> | Type in every pane | `sync-panes` |

## Tab

| Keys | Does | Action |
|---|---|---|
| <kbd>c</kbd> | New tab | `new-tab` |
| <kbd>X</kbd> | Kill tab… | `close-tab` |
| <kbd>0</kbd>–<kbd>9</kbd> | Go to tab | `select-tab` |
| <kbd>Tab</kbd> <kbd>n</kbd> | Next tab | `next-tab` |
| <kbd>p</kbd> | Previous tab | `previous-tab` |
| <kbd>t</kbd> | Last tab | `last-tab` |
| <kbd>w</kbd> | Go to tab… | `tab-picker` |
| <kbd>,</kbd> | Rename tab… | `rename-tab` |
| <kbd>&lt;</kbd> | Move tab left | `move-tab` |
| <kbd>&gt;</kbd> | Move tab right | `move-tab` |
| <kbd>G</kbd> | New tab in folder… | `go-to-directory` |

## Session

| Keys | Does | Action |
|---|---|---|
| <kbd>C</kbd> | New session… | `new-session` |
| <kbd>T</kbd> | New worktree… | `new-worktree` |
| <kbd>s</kbd> | Go to session… | `session-picker` |
| <kbd>N</kbd> | Next session | `next-session` |
| <kbd>P</kbd> | Previous session | `previous-session` |
| <kbd>)</kbd> | Last session | `last-session` |
| <kbd>$</kbd> | Rename session… | `rename-session` |
| <kbd>O</kbd> | Organize everything | `organize` |

## phux

| Keys | Does | Action |
|---|---|---|
| <kbd>d</kbd> | Detach | `detach` |
| <kbd>:</kbd> <kbd>?</kbd> <kbd>Space</kbd> | Command palette | `command-palette` |
| <kbd>A</kbd> | Agents | `agent-fleet` |
| <kbd>b</kbd> | Toggle sidebar | `toggle-sidebar` |
| <kbd>S</kbd> | Settings | `settings` |
| <kbd>B</kbd> | Report a bug | `report-bug` |
| <kbd>a</kbd> | Cycle agents filter | `agents-filter` |
| <kbd>e</kbd> | Focus sidebar | `focus-sidebar` |
| <kbd>R</kbd> | Resize mode | `enter-mode` |

## Without the prefix

No global bindings ship, so every key without the prefix goes to the program in the pane. Add your own under `[keybindings.global]`.

## Key modes

While a mode is on, its keys work without the prefix and the status bar shows its name. <kbd>Esc</kbd> leaves any mode that does not bind it. See [Key modes](../keys.md#key-modes).

### resize

Press <kbd>C-a</kbd>, then <kbd>R</kbd>. Keys the mode does not bind do nothing while it is on.

| Keys | Action |
|---|---|
| <kbd>Down</kbd> | `resize-pane` `amount=1 direction=down` |
| <kbd>Enter</kbd> | `exit-mode` |
| <kbd>H</kbd> | `resize-pane` `amount=5 direction=left` |
| <kbd>J</kbd> | `resize-pane` `amount=5 direction=down` |
| <kbd>K</kbd> | `resize-pane` `amount=5 direction=up` |
| <kbd>L</kbd> | `resize-pane` `amount=5 direction=right` |
| <kbd>Left</kbd> | `resize-pane` `amount=1 direction=left` |
| <kbd>Right</kbd> | `resize-pane` `amount=1 direction=right` |
| <kbd>Up</kbd> | `resize-pane` `amount=1 direction=up` |
| <kbd>h</kbd> | `resize-pane` `amount=1 direction=left` |
| <kbd>j</kbd> | `resize-pane` `amount=1 direction=down` |
| <kbd>k</kbd> | `resize-pane` `amount=1 direction=up` |
| <kbd>l</kbd> | `resize-pane` `amount=1 direction=right` |
