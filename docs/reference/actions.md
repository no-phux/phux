# Actions

Every action a key binding, palette row, context menu, or hook can dispatch, with its parameters.

<!--
GENERATED FILE - do not edit. A unit test byte-compares this page
against `phux gen-reference-docs` output and fails on any drift, so
hand edits do not survive. Regenerate with `just docs-gen`.
-->

An action is what a keybinding, palette row, context-menu entry, or hook binds to: a bare name, or a name plus parameters (`{ action = "split-pane", direction = "vertical" }` in config TOML). The table lists every action the TUI dispatcher handles, in the canonical `ACTION_NAMES` order; unit tests pin this inventory to the dispatcher and the command palette, so an action appears here exactly when the binary handles it.

The **Palette** column is the command-palette section the action is offered under; a dash means the palette deliberately has no row for it (reasons follow the table). An empty **Parameters** cell means the action takes none. An older name after a description (tmux's `new-window` for `new-tab`) still works in config key bindings, `phux config keys`, and palette search.

| Action | Palette | Parameters | Description |
|---|---|---|---|
| `approvals` | Session |  | Review pending credential requests and held actions on the attached server |
| `approval-review` | — | `id` (approval identity) | Read and review one pending approval before deciding |
| `approval-decide` | — | `id`, `decision` = `approve` \| `deny` | Submit one explicit approval decision without retrying |
| `split-pane` | Pane | `direction` = `horizontal` \| `vertical`; `host?` (satellite); `resource?` (`@N` or `host/@N`) | Split the focused pane side-by-side (vertical divider) |
| `move-pane` | Pane | `target` (local pane id; picker-supplied) | Move the focused pane beside another pane… |
| `kill-pane` | Pane | `terminals?` (selector the confirm committed; omitted opens the confirm) | Kill the focused pane's terminal… |
| `close-view` | Pane |  | Hide the focused pane; its terminal keeps running |
| `reopen-views` | Tab |  | Show hidden terminals, one tab each |
| `new-tab` | Tab | `cwd?` (working directory on the attached server's host) | Open a new tab (also `new-window`) |
| `go-to-directory` | Tab | `path?` (absolute, `~`, or `~/...`; bare starts at the focused pane's directory) | Browse directories on the attached server's host and open a new tab in one |
| `find-path` | Pane | `path?` (directory to browse; defaults to the focused pane's directory) | Browse or fuzzy-search host paths and insert a literal path into the focused pane |
| `insert-path` | Pane | `path` (selected absolute path) | Insert a selected host path without running the command |
| `answer-ask` | — | `id` (the question's id); `text?` (the answer typed into the pane; omitted only withdraws) | Answer the focused pane's question, or put it away unanswered |
| `close-tab` | Tab | `terminals?` (selectors the confirm committed; omitted opens the confirm) | Kill the active tab's terminals… (also `kill-window`) |
| `kill-session` | Session | `id`, `name` (optional pinned session; defaults to current) | Confirm ending all session work, including resources added meanwhile, and delete it |
| `delete-empty-session` | Session | `id`, `name` (optional pinned session; defaults to current) | Confirm deletion of an empty session; never ends its panes |
| `organize` | Session |  | Put every tab in the session of the repository that most of it is in |
| `organize-session` | Session |  | Move this session's tabs to the sessions they belong in; other sessions stay |
| `organize-undo` | Session |  | Reverse the last organize run: tabs move back, renames revert, created sessions go |
| `session-actions` | — | `id`, `name`, `host` (pinned picker identity) | Open management for the selected session row |
| `next-tab` | Tab |  | Switch to the next tab (also `next-window`) |
| `previous-tab` | Tab |  | Switch to the previous tab (also `previous-window`) |
| `last-tab` | Tab |  | Switch back to the tab you were on before this one (also `last-window`) |
| `select-tab` | — | `index` (0-based tab position); `toggle = true` goes to the last tab when `index` is the one shown | Focus the tab at a given index (also `select-window`) |
| `move-tab` | — | `index` (0-based destination) or `delta` (signed slots, e.g. `-1`); clamped to the ends | Move the active tab to another position in the tab order (also `move-window`) |
| `rename-tab` | Tab | `name?` (bare opens an interactive prompt) | Rename the active tab (interactive prompt) (also `rename-window`) |
| `lock-tab` | Tab |  | Lock the active tab: closing it or its last pane is refused until unlocked (also `lock-window`) |
| `unlock-tab` | Tab |  | Unlock the active tab so it can be closed again (also `unlock-window`) |
| `rename-session` | Session | `name?` (bare opens an interactive prompt) | Rename the current session (interactive prompt) |
| `focus-direction` | Pane | `direction` = `left` \| `right` \| `up` \| `down` | Move focus to the pane on the left |
| `resize-pane` | Pane | `direction` = `left` \| `right` \| `up` \| `down`; `amount` (cells) | Grow the focused pane to the left |
| `show-help` | — |  | Open the fuzzy commands and help finder |
| `getting-started` | phux |  | Getting started: detach, return, the Agents list, and command discovery |
| `copy-mode` | — |  | Enter copy-mode on the focused pane (scrollback navigation, search, selection, yank) |
| `copy-mode-key` | — | `key` (the built-in key, e.g. `j` or `C-b`) | In the `copy-mode` key mode, make a key stand for a built-in copy-mode key |
| `clear-selection` | — |  | In copy mode, drop the selection and stay where you are |
| `scroll-page-up` | — |  | Scroll the focused pane's history up a page |
| `scroll-page-down` | — |  | Scroll the focused pane's history down a page |
| `scroll-half-page-up` | — |  | Scroll the focused pane's history up half a page |
| `scroll-half-page-down` | — |  | Scroll the focused pane's history down half a page |
| `scroll-to-top` | — |  | Scroll the focused pane to the top of its history |
| `scroll-to-bottom` | — |  | Scroll the focused pane back to the live screen |
| `lock-size` | phux |  | Keep this client's pane sizes: other clients see them letterboxed or cropped |
| `unlock-size` | phux |  | Let defaults.window-size size the panes again |
| `detach` | phux |  | Detach this client from the session |
| `next-pane` | Pane |  | Cycle focus to the next pane |
| `previous-pane` | Pane |  | Cycle focus to the previous pane |
| `last-pane` | Pane |  | Jump back to the previously focused pane |
| `next-split-tab` | Pane |  | Show the focused split's next tab (also `next-slot-tab`) |
| `previous-split-tab` | Pane |  | Show the focused split's previous tab (also `previous-slot-tab`) |
| `toggle-zoom` | Pane |  | Zoom the focused pane to fill the tab (toggle) |
| `toggle-sidebar` | phux |  | Show or hide the sidebar (toggle) |
| `focus-sidebar` | phux |  | Move the keyboard into the sidebar: arrows or j/k move, Enter opens, Esc returns |
| `command-palette` | — |  | Open the fuzzy commands and help finder |
| `context-menu` | Pane |  | Open the context menu for the focused pane |
| `tab-picker` | Tab |  | Pick a tab from all sessions (grouped) (also `window-picker`) |
| `session-picker` | Session |  | Browse sessions and live host availability |
| `agent-fleet` | phux |  | Every agent, its state, and whether it needs you |
| `fork-agent` | Pane | `place?` = `split` \| `tab` | Copy the focused agent's conversation into a new pane beside it |
| `agents-filter` | phux | `scope` (`all`, `session`, `attention`, or `next`), `host` (`all`, `here`, a satellite name, or `next`); both optional | Narrow the sidebar's Agents panel: every agent, this session's, or the ones that need you, on one machine or all of them. Bare, steps to the next scope |
| `focus-pane` | — | `tab` (tab index; `window` also works), `pane` (pane number in the tab, counted depth-first) | Focus a pane by tab index and pane number |
| `display-panes` | Pane |  | Number every pane in the tab; press a number to focus that pane |
| `next-attention` | Pane |  | Jump to the next pane waiting for an answer |
| `next-unseen` | Pane |  | Jump to the next waiting pane, then to what nobody has seen, finishes and bells first |
| `find-in-panes` | Pane | `text?` (bare opens an interactive prompt) | Find text in every pane's screen and history, then go to a match in copy mode |
| `find-jump` | — | `resource` (`@N`, or `host/@N` for a pane on another machine); `text`; `nth?` (which match, counting from the newest); `session?` (the pane's session, when it is not this one) | Go to a pane and open copy mode on a match of its text |
| `jump-to-command` | Pane |  | List the commands run in the focused pane, whose shell has to mark them (`defaults.shell-integration`), and scroll to the one you choose |
| `return-from-attention` | Pane |  | Return to where attention navigation started |
| `navigate-back` | Pane |  | Go back to the pane, tab, session or machine visited before this one |
| `navigate-forward` | Pane |  | Go forward again after navigating back |
| `switch-session` | — | `name`; `tab?` (tab index to select after the switch; `window?` also works); `pane?` (pane number to focus in that tab, counted depth-first); `host?` (a satellite of this hub: opens that session's active pane here through the relay instead of re-attaching) | Re-attach this client to another session |
| `switch-host` | — | `host` (a registered host name, or `local` for this machine); `name` (the session there) | Re-attach this terminal to a session on another machine |
| `toggle-project-group` | — | `project` (the project group's key, as the sidebar header carries it) | Collapse or expand one project group in the sidebar's Sessions zone |
| `new-session` | Session | `name?` (bare opens an interactive prompt); `cwd?`; `host?` | Create a new session and switch to it |
| `new-worktree` | Session | `branch?` (bare opens an interactive prompt); `cwd?` picks the repository | Create a git worktree for a new branch and switch to its session |
| `sync-panes` | Pane |  | Send what you type to every pane in the tab, until run again |
| `restore-sessions` | Session |  | Relaunch the panes a server restart ended, resuming their agents |
| `url-picker` | Pane |  | List the links in the focused pane and copy the one you choose |
| `copy-pane-id` | Pane |  | Copy the focused pane's id (`@N`, or `HOST/@N` on a linked machine) |
| `copy-pane-link` | Pane |  | Copy the focused pane's `phux://pane/...` link |
| `notify-mode` | Pane | `mode?` = `on` \| `unread-only` \| `off` | Leave out the news of the focused pane on every client; bare mutes it or unmutes it |
| `copy-text` | — | `text` | Copy the given text to the clipboard |
| `answer-pick` | — | `resource` (the pane), `id` (the pick's ask id), `text?` (omitted cancels) | Answer a `phux pick` in a pane: type the choice and Enter, or Escape |
| `popup` | Pane | `command?` (bare opens an interactive prompt); `cwd?` | Run a command in a floating pane that closes when it succeeds |
| `last-session` | Session |  | Switch back to the previous session |
| `next-session` | Session |  | Switch to the next session by name |
| `previous-session` | Session |  | Switch to the previous session by name |
| `take-input` | Pane |  | Take the wheel: seize exclusive input over the focused pane |
| `give-input` | Pane |  | Give back the wheel: release the focused pane's input lease |
| `signal-terminal` | Pane | `signal` = `interrupt` \| `freeze` \| `resume` \| `terminate` \| `kill` | Signal the focused pane's process group (freeze, resume, kill) |
| `set-pane` | Pane | `mouse` = `on` \| `off` \| `toggle` | Toggle mouse capture for the focused pane |
| `plugin-action` | — | `plugin` (the plugin's id), `id` (the manifest action's id) | Run an enabled plugin's manifest action |
| `plugin-pane` | — | `plugin`, `pane` | Open an enabled plugin's manifest pane |
| `reload-config` | phux |  | Reload the config file (keybindings, theme, status bar) |
| `extension-health` | phux |  | Inspect this client's extension registrations, unsupported effects and shared owner health |
| `settings` | phux |  | Settings: browse, search, and edit every option in place |
| `report-bug` | phux | `note?` (optional free-text description) | Write a local bug report (session, logs, screen) and copy its path |
| `rec-mark` | phux | `label?` (bare chord writes an empty marker) | Drop an asciicast marker into the recording in progress |
| `enter-mode` | — | `name` (a `[keybindings.modes.<name>]` table); `once?` (`true` leaves after one of the mode's keys) | Turn on a key mode: its keys work without the prefix until exit-mode or Esc |
| `exit-mode` | — |  | Leave the active key mode |

Why the dash rows have no palette entry:

- `approval-review` — opened from the approvals picker.
- `approval-decide` — committed by the approval review overlay.
- `copy-mode-key` — it only means something as an entry of `[keybindings.modes.copy-mode]`.
- `clear-selection` — it only means something as an entry of `[keybindings.modes.copy-mode]`.
- `scroll-page-up` — made for a key, such as `"S-PageUp" = "scroll-page-up"` in `[keybindings.global]`.
- `scroll-page-down` — made for a key, such as `"S-PageUp" = "scroll-page-up"` in `[keybindings.global]`.
- `scroll-half-page-up` — made for a key, such as `"S-PageUp" = "scroll-page-up"` in `[keybindings.global]`.
- `scroll-half-page-down` — made for a key, such as `"S-PageUp" = "scroll-page-up"` in `[keybindings.global]`.
- `scroll-to-top` — made for a key, such as `"S-PageUp" = "scroll-page-up"` in `[keybindings.global]`.
- `scroll-to-bottom` — made for a key, such as `"S-PageUp" = "scroll-page-up"` in `[keybindings.global]`.
- `answer-pick` — it is what a row of the `phux pick` picker does.
- `answer-ask` — committed by a question's rows, which `next-attention` opens on an asking pane.
- `copy-text` — it is what a row of the link picker does; on its own it has no text to copy.
- `command-palette` — it is an entry alias for the finder, so listing it inside the finder would recurse.
- `show-help` — it is an entry alias for the same finder as `command-palette`, so listing it would duplicate that surface.
- `select-tab` — parameterized by `index`, which the palette has no UI to collect; the tab picker is the surface for "jump to tab N".
- `move-tab` — parameterized by direction; bound to `<` and `>` under the leader, offered in the tab context menu, and done by dragging a tab or a sidebar tab row.
- `session-actions` — opened by Tab in the session picker or right-click on a sidebar session.
- `switch-session` — requires a `name` arg supplied by the session picker (or the fleet's foreign rows), so a bare palette row would have no target to act on.
- `switch-host` — requires `host` and `name` args supplied by the sidebar's machine segments or the session picker's machine sections, so a bare palette row would have no target to act on.
- `toggle-project-group` — requires the `project` arg the sidebar's project group header supplies, so a bare palette row would have no project group to act on.
- `copy-mode` — a modal input surface entered from its keybinding, not a one-shot command the palette can commit.
- `plugin-action` — its palette rows are built dynamically from enabled plugins' manifests, one per manifest action, carrying `plugin`/`id` args a static row could not supply.
- `plugin-pane` — same shape as `plugin-action`: dynamic rows from enabled plugins' manifest `[[panes]]`, carrying `plugin`/`pane` args.
- `find-jump` — it is what a row of the find-in-panes results does; on its own it has no match to go to.
- `focus-pane` — parameterized by coordinates only the agent-fleet dashboard's rows can supply (the `select-tab` precedent).
- `enter-mode` — parameterized by `name`, a mode the config defines; reached from its binding (the shipped resize mode is the prefix then `R`).
- `exit-mode` — only meaningful inside a key mode, where its own key (or Esc) reaches it.
