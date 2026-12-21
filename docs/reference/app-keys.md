# Desktop app shortcuts

Every command the phux desktop app has, with the name `[rune.keys]` binds it by and its keys on macOS and on Linux.

<!--
GENERATED FILE - do not edit. A unit test in the desktop app
(`app_keys_reference_is_current`) byte-compares this page against the
app's command table and fails on any drift, so hand edits do not
survive. Regenerate with `just docs-gen`.
-->

The command palette (<kbd>⌘K</kbd>, or <kbd>Ctrl+Shift+K</kbd> on Linux) finds every command by its title. To change a key, bind the name in `[rune.keys]`; see [Key bindings](../keys.md#rune-shortcuts). A dash means the command has no key until you bind one.

| Command | `[rune.keys]` name | macOS | Linux |
|---|---|---|---|
| New tab | `new-terminal` | <kbd>⌘T</kbd> | <kbd>Ctrl+Shift+T</kbd> |
| New window | `new-window` | <kbd>⌘N</kbd> | <kbd>Ctrl+Alt+Shift+N</kbd> |
| New session | `new-session` | <kbd>⇧⌘N</kbd> | <kbd>Ctrl+Shift+N</kbd> |
| Jump to what needs you | `jump-to-attention` | <kbd>⌘J</kbd> <kbd>⇧⌘A</kbd> | <kbd>Ctrl+Shift+J</kbd> |
| Open inbox | `inbox` | <kbd>⌘I</kbd> | <kbd>Ctrl+Shift+I</kbd> |
| Show changes | `changes` | — | — |
| Run command in popup… | `popup` | — | — |
| Copy settings as TOML | `copy-config` | — | — |
| Restore sessions | `restore-sessions` | — | — |
| Restart stopped pane… | `review-raw-relaunch` | — | — |
| Open Galaxy | `galaxy` | — | — |
| Settings | `settings` | <kbd>⌘,</kbd> | <kbd>Ctrl+Shift+,</kbd> |
| Change theme | `change-theme` | — | — |
| Switch session | `switch-session` | <kbd>⇧⌘S</kbd> | <kbd>Ctrl+Shift+S</kbd> |
| Insert path | `insert-path` | <kbd>⇧⌘I</kbd> <kbd>⌥;</kbd> | <kbd>Ctrl+Shift+;</kbd> |
| Screenshot to terminal | `screenshot` | <kbd>⇧⌘O</kbd> | <kbd>Ctrl+Shift+O</kbd> |
| Quick Look | `quick-look` | <kbd>⌘Y</kbd> | — |
| Keyboard shortcuts | `keyboard-shortcuts` | — | — |
| Keyboard shortcuts: essentials | `essential-shortcuts` | — | — |
| Get started | `get-started` | — | — |
| Manage permissions | `manage-permissions` | — | — |
| Check for updates | `check-for-updates` | — | — |
| Update now | `install-update` | — | — |
| Switch or add host | `machines` | — | — |
| Check this computer | `what-works-here` | — | — |
| Pair a phone | `pair-phone` | — | — |
| Retry connection | `retry-connection` | — | — |
| Copy diagnostics | `copy-diagnostics` | — | — |
| Rename session | `rename-session` | — | — |
| Rename tab | `rename-tab` | — | — |
| Lock or unlock tab | `lock-tab` | — | — |
| Close session | `close-session` | — | — |
| Split right | `split-right` | <kbd>⌘D</kbd> | <kbd>Ctrl+Shift+D</kbd> |
| Split on another host… | `split-on-host` | — | — |
| Split down | `split-down` | <kbd>⇧⌘D</kbd> | <kbd>Ctrl+Shift+E</kbd> |
| Zoom pane | `zoom-pane` | <kbd>⇧⌘↩</kbd> | <kbd>Ctrl+Shift+Enter</kbd> |
| Close pane | `close-terminal` | <kbd>⌘W</kbd> | <kbd>Ctrl+Shift+W</kbd> |
| Close tab | `close-tab` | <kbd>⇧⌘W</kbd> | <kbd>Ctrl+Alt+Shift+W</kbd> |
| Close other tabs | `close-other-tabs` | — | — |
| Close tabs to the right | `close-tabs-to-right` | — | — |
| Move pane to new tab | `break-pane-to-tab` | — | — |
| Close other panes | `close-other-panes` | — | — |
| Undo close | `reopen-closed-tab` | <kbd>⇧⌘T</kbd> | — |
| Find in terminal | `find` | <kbd>⌘F</kbd> | <kbd>Ctrl+Shift+F</kbd> |
| Copy mode | `copy-mode` | <kbd>⇧⌘C</kbd> | <kbd>Ctrl+Shift+X</kbd> |
| Find selected text | `find-selection` | <kbd>⌘E</kbd> | <kbd>Ctrl+Alt+Shift+E</kbd> |
| Focus pane left | `focus-left` | <kbd>⌥⌘←</kbd> | <kbd>Ctrl+Alt+←</kbd> |
| Focus pane right | `focus-right` | <kbd>⌥⌘→</kbd> | <kbd>Ctrl+Alt+→</kbd> |
| Focus pane up | `focus-up` | <kbd>⌥⌘↑</kbd> | <kbd>Ctrl+Alt+↑</kbd> |
| Focus pane down | `focus-down` | <kbd>⌥⌘↓</kbd> | <kbd>Ctrl+Alt+↓</kbd> |
| Resize pane left | `resize-left` | — | — |
| Resize pane right | `resize-right` | — | — |
| Resize pane up | `resize-up` | — | — |
| Resize pane down | `resize-down` | — | — |
| Next pane | `next-terminal` | <kbd>⌘]</kbd> | <kbd>Ctrl+Shift+]</kbd> |
| Previous pane | `previous-terminal` | <kbd>⌘[</kbd> | <kbd>Ctrl+Shift+[</kbd> |
| Next pane in session | `next-terminal-in-session` | <kbd>⌘→</kbd> | — |
| Previous pane in session | `previous-terminal-in-session` | <kbd>⌘←</kbd> | — |
| Next session | `next-session` | <kbd>⌘↓</kbd> | — |
| Previous session | `previous-session` | <kbd>⌘↑</kbd> | — |
| Next tab | `next-tab` | <kbd>⇧⌘]</kbd> | <kbd>Ctrl+Shift+PgDn</kbd> |
| Previous tab | `previous-tab` | <kbd>⇧⌘[</kbd> | <kbd>Ctrl+Shift+PgUp</kbd> |
| Last pane | `last-pane` | — | — |
| Last tab | `last-tab` | — | — |
| Next tab in split | `next-split-tab` | <kbd>⇧⌘→</kbd> | <kbd>Ctrl+Shift+→</kbd> |
| Previous tab in split | `previous-split-tab` | <kbd>⇧⌘←</kbd> | <kbd>Ctrl+Shift+←</kbd> |
| Toggle sidebar | `toggle-sidebar` | <kbd>⌘B</kbd> | <kbd>Ctrl+Shift+B</kbd> |
| Focus sidebar | `focus-sidebar` | <kbd>⇧⌘B</kbd> | <kbd>Ctrl+Alt+Shift+B</kbd> |
| Focus next region | `focus-next-region` | <kbd>⌃F6</kbd> | <kbd>Ctrl+F6</kbd> |
| Focus previous region | `focus-previous-region` | <kbd>⌃⇧F6</kbd> | <kbd>Ctrl+Shift+F6</kbd> |
| Move tab left | `move-tab-left` | <kbd>⌃⌘←</kbd> | <kbd>Ctrl+Alt+Shift+PgUp</kbd> |
| Move tab right | `move-tab-right` | <kbd>⌃⌘→</kbd> | <kbd>Ctrl+Alt+Shift+PgDn</kbd> |
| Move session up | `move-session-up` | <kbd>⌃⌘↑</kbd> | — |
| Move session down | `move-session-down` | <kbd>⌃⌘↓</kbd> | — |
| Show pane numbers | `display-panes` | <kbd>⌘'</kbd> | <kbd>Ctrl+Shift+'</kbd> |
| Type in every pane of tab | `sync-panes` | <kbd>⌥⌘I</kbd> | <kbd>Ctrl+Alt+Shift+I</kbd> |
| Toggle full screen | `toggle-full-screen` | <kbd>⌃⌘F</kbd> | — |
| Copy selection | `copy` | <kbd>⌘C</kbd> | <kbd>Ctrl+Shift+C</kbd> <kbd>Ctrl+Insert</kbd> |
| Paste | `paste` | <kbd>⌘V</kbd> | <kbd>Ctrl+Shift+V</kbd> <kbd>Shift+Insert</kbd> |
| Select all | `select-all` | <kbd>⌘A</kbd> | <kbd>Ctrl+Shift+A</kbd> |
| Bigger text | `zoom-in` | <kbd>⌘=</kbd> <kbd>⇧⌘=</kbd> | <kbd>Ctrl+Shift+=</kbd> |
| Smaller text | `zoom-out` | <kbd>⌘-</kbd> | <kbd>Ctrl+Shift+-</kbd> |
| Default text size | `zoom-reset` | <kbd>⌘0</kbd> | <kbd>Ctrl+Shift+0</kbd> |
| Bigger interface | `interface-bigger` | <kbd>⌥⌘=</kbd> <kbd>⌥⇧⌘=</kbd> | <kbd>Ctrl+Alt+Shift+=</kbd> |
| Smaller interface | `interface-smaller` | <kbd>⌥⌘-</kbd> | <kbd>Ctrl+Alt+Shift+-</kbd> |
| Default interface size | `interface-reset` | <kbd>⌥⌘0</kbd> | <kbd>Ctrl+Alt+Shift+0</kbd> |
| Scroll to top of history | `scroll-to-top` | <kbd>⌘↖</kbd> | <kbd>Ctrl+Shift+Home</kbd> |
| Scroll to bottom | `scroll-to-bottom` | <kbd>⌘L</kbd> <kbd>⌘↘</kbd> | <kbd>Ctrl+Shift+L</kbd> <kbd>Ctrl+Shift+End</kbd> |
| Jump to previous prompt | `prompt-up` | <kbd>⇧⌘↑</kbd> | <kbd>Ctrl+Shift+↑</kbd> |
| Jump to next prompt | `prompt-down` | <kbd>⇧⌘↓</kbd> | <kbd>Ctrl+Shift+↓</kbd> |
| Scroll page up | `scroll-page-up` | — | — |
| Scroll page down | `scroll-page-down` | — | — |
| Scroll half a page up | `scroll-half-page-up` | — | — |
| Scroll half a page down | `scroll-half-page-down` | — | — |
| Clear selection | `clear-selection` | — | — |
| Command palette | `palette` | <kbd>⌘P</kbd> <kbd>⌘K</kbd> <kbd>⇧⌘P</kbd> | <kbd>Ctrl+Shift+P</kbd> <kbd>Ctrl+Shift+K</kbd> |
| Find next | `find-next` | <kbd>⌘G</kbd> | <kbd>Ctrl+Shift+G</kbd> |
| Find previous | `find-previous` | <kbd>⇧⌘G</kbd> | <kbd>Ctrl+Alt+Shift+G</kbd> |
| Just the terminal UI | `bare` | <kbd>⌥⇧⌘T</kbd> | <kbd>Ctrl+Alt+Shift+T</kbd> |
| Tab 1 | `tab-1` | <kbd>⌘1</kbd> | <kbd>Ctrl+Shift+1</kbd> |
| Tab 2 | `tab-2` | <kbd>⌘2</kbd> | <kbd>Ctrl+Shift+2</kbd> |
| Tab 3 | `tab-3` | <kbd>⌘3</kbd> | <kbd>Ctrl+Shift+3</kbd> |
| Tab 4 | `tab-4` | <kbd>⌘4</kbd> | <kbd>Ctrl+Shift+4</kbd> |
| Tab 5 | `tab-5` | <kbd>⌘5</kbd> | <kbd>Ctrl+Shift+5</kbd> |
| Tab 6 | `tab-6` | <kbd>⌘6</kbd> | <kbd>Ctrl+Shift+6</kbd> |
| Tab 7 | `tab-7` | <kbd>⌘7</kbd> | <kbd>Ctrl+Shift+7</kbd> |
| Tab 8 | `tab-8` | <kbd>⌘8</kbd> | <kbd>Ctrl+Shift+8</kbd> |
| Tab 9 | `tab-9` | <kbd>⌘9</kbd> | <kbd>Ctrl+Shift+9</kbd> |
