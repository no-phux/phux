# How far the Blood terminal client is

Written by `just blood-tui-check --record`; do not edit it. The Blood client is
done when nothing is missing in the first two rows and every test below passes.

```sh
just blood-tui-check           # measure it again; fails when something that worked stops
just blood-tui attach          # try it: any `phux` arguments work
```

## What it does

61 of 63 probes pass; the Rust UI passes all of them.
[`items.toml`](./items.toml) ranks everything the Rust UI does. An item works when every
probe for it passes, and counts as missing while it has none.

| Needed | Works | Missing | Of those, unprobed |
|---|---|---|---|
| daily | 46 | 4 | 4 |
| weekly | 51 | 26 | 22 |
| seldom | 0 | 70 | 70 |

**daily, no probe yet:** `frame:ERROR`, `frame:COMMAND_RESULT`, `frame:METADATA_VALUE`, `config:keybindings.defaults`.

**weekly, failing a probe:** `action:focus-sidebar` (keyboard-in-sidebar), `action:take-input` (take-the-keyboard), `action:give-input` (take-the-keyboard), `overlay:SidebarCursor` (keyboard-in-sidebar).

**weekly, no probe yet:** `frame:BOOTSTRAP_TOMBSTONE`, `frame:HISTORY_REJECTED`, `frame:HISTORY_TOMBSTONE`, `frame:RESOURCE_MOVED`, `action:move-pane`, `action:focus-pane`, `action:agent-fleet`, `action:clear-selection`, `action:copy-text`, `widget:cwd`, `widget:exit`, `config:[chrome]`, `config:chrome.compact-cols`, `config:chrome.compact-rows`, `config:defaults.clipboard-read`, `config:[notifications]`, `config:notifications.blocked`, `config:notifications.done`, `config:notifications.mode`, `config:notifications.from-programs`, `config:notifications.suppress-focused`, `config:notifications.terminal-protocol`.

**seldom, no probe yet:** `frame:BELL`, `frame:DIRECTORY_LISTING`, `frame:PATH_RESULTS`, `action:close-view`, `action:reopen-views`, `action:go-to-directory`, `action:find-path`, `action:insert-path`, `action:delete-empty-session`, `action:organize`, `action:organize-session`, `action:organize-undo`, `action:session-actions`, `action:lock-tab`, `action:unlock-tab`, `action:lock-size`, `action:unlock-size`, `action:next-split-tab`, `action:previous-split-tab`, `action:fork-agent`, `action:agents-filter`, `action:next-unseen`, `action:return-from-attention`, `action:navigate-back`, `action:navigate-forward`, `action:switch-host`, `action:toggle-project-group`, `action:new-worktree`, `action:restore-sessions`, `action:copy-pane-id`, `action:copy-pane-link`, `action:answer-pick`, `action:popup`, `action:signal-terminal`, `action:set-pane`, `action:plugin-action`, `action:plugin-pane`, `action:approvals`, `action:approval-review`, `action:approval-decide`, `action:extension-health`, `action:settings`, `action:report-bug`, `action:rec-mark`, `action:getting-started`, `overlay:SettingsOverlay`, `overlay:PathPicker`, `overlay:PickOverlay`, `overlay:Review`, `overlay:Dialog`, `overlay:ClipboardReadOverlay`, `overlay:OpenUrlOverlay`, `overlay:AgentSignOverlay`, `widget:exec`, `widget:switch`, `widget:help-hints`, `config:[host]`, `config:[[sessions]]`, `config:[[icons]]`, `config:[[plugins]]`, `config:sidebar.agents-share`, `config:sidebar.hosts`, `config:sidebar.hosts-refresh-secs`, `config:sidebar.recent-first`, `config:chrome.dim-unfocused`, `config:chrome.new-tab-after-current`, `config:notifications.sound`, `config:[update]`, `config:update.check`, `config:defaults.lock-size`.

## phux's own end-to-end tests

11 of 20 pass with the Blood client in the Rust UI's place, unchanged.

| Test | Result |
|---|---|
| `send_keys_e2e::send_submit_counts_events_before_a_tagged_pane_times_out` | pass |
| `failure_ux_e2e::enabled_builtin_reaches_the_command_palette` | **fail** |
| `failure_ux_e2e::enabling_builtin_reloads_the_attached_palette` | **fail** |
| `failure_ux_e2e::malformed_chord_keeps_detach_alive` | **fail** |
| `ask_e2e::a_question_asked_while_detached_is_shown_after_attach` | pass |
| `ask_e2e::c_a_q_shows_a_question_and_a_key_answers_it` | pass |
| `attach_roles_e2e::attach_take_seizes_and_attach_viewer_cannot_type` | **fail** |
| `clipboard_e2e::a_copy_reaches_the_attached_terminal_and_a_denied_paste_names_the_policy` | pass |
| `clipboard_e2e::an_allowed_paste_prints_what_the_attached_terminal_answers` | pass |
| `cursor_color_e2e::a_program_cursor_colour_reaches_the_host_and_detach_resets_it` | pass |
| `fleet_sidebar_e2e::deferred_peer_sweep_still_describes_the_spaces_roster` | **fail** |
| `ghostty_theme_e2e::an_installed_ghostty_theme_paints_the_chrome` | **fail** |
| `notice_expiry_e2e::a_notice_expires_while_a_pane_keeps_printing` | pass |
| `open_url_e2e::a_panes_browser_asks_the_attached_client_and_falls_back_when_declined` | **fail** |
| `plugin_surfaces_e2e::palette_and_key_capture_the_same_invoking_selection` | **fail** |
| `plugin_surfaces_e2e::plugin_overlay_and_sidebar_section_drive_a_real_tui` | **fail** |
| `resize_e2e::attach_sizes_the_pane_to_the_viewport_minus_the_status_bar` | pass |
| `spatial_e2e::spatial_cli_persists_topology_and_preserves_attached_focus` | pass |
| `spatial_e2e::last_tiny_view_detach_restores_headless_geometry_and_keeps_the_shell` | pass |
| `update_notice_e2e::harness_attach_hides_a_stubbed_newer_release` | pass |

Not applicable:

- `automation_e2e::controller_client_e2e::watch_json_distinguishes_tui_cli_and_mcp`: expects the Rust client's own name; this client says bphux.
- `lifecycle_e2e::failure_ux_e2e::attaching_a_missing_session_names_phux_new`: `phux` refuses before it starts a client.
- `terminal_e2e::quic_restore_e2e`: attaches over QUIC; the Blood client only speaks to a local socket.
- `terminal_e2e::native_e2e`: `phux native`, a client of its own with no chrome.
- `terminal_e2e::decision`: approval decisions, behind a feature of their own; not an attach.
- `credentials_e2e`: `phux credentials`, not an attach.
- `first_five_minutes_e2e`: tests an installed release, which has no Blood client.
- `lifecycle_e2e::pair_enable_e2e`: `phux pair`, not an attach.
- `lifecycle_e2e::host_add_e2e`: attaches to another machine.
- `lifecycle_e2e::relay_route_e2e`: attaches to another machine.
- `lifecycle_e2e::remote_target_e2e`: attaches to another machine.
- `lifecycle_e2e::ssh_bootstrap_e2e`: attaches to another machine.
- `lifecycle_e2e::workload_e2e`: `phux workload`, not an attach.
- `phux-tui`: crates/phux-tui/tests calls the Rust UI's own functions, with no client process.
