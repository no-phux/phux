# How far the Blood terminal client is

Written by `just blood-tui-check --record`; do not edit it. The Blood client is
done when nothing is missing in the first two rows and every test below passes.

```sh
just blood-tui-check           # measure it again; fails when something that worked stops
just blood-tui attach          # try it: any `phux` arguments work
```

## What it does

135 of 135 probes pass; the Rust UI passes all of them.
[`items.toml`](./items.toml) ranks everything the Rust UI does. An item works when every
probe for it passes, and counts as missing while it has none.

Those are with libghostty in the server. With [the Blood engine](../ghostty) there,
120 of 120 probes and 21 of 21 of the tests below pass.

| Needed | Works | Missing | Of those, unprobed |
|---|---|---|---|
| daily | 50 | 0 | 0 |
| weekly | 77 | 1 | 1 |
| seldom | 34 | 36 | 36 |

**weekly, no probe yet:** `frame:RESOURCE_MOVED`.

`frame:RESOURCE_MOVED` has none because it only answers a request that phux's terminal UI never makes.

**seldom, no probe yet:** `frame:BELL`, `action:organize-session`, `action:lock-tab`, `action:unlock-tab`, `action:next-split-tab`, `action:previous-split-tab`, `action:switch-host`, `action:answer-pick`, `action:signal-terminal`, `action:plugin-action`, `action:plugin-pane`, `action:approval-review`, `action:approval-decide`, `action:settings`, `overlay:SettingsOverlay`, `overlay:PathPicker`, `overlay:PickOverlay`, `overlay:Review`, `overlay:Dialog`, `overlay:ClipboardReadOverlay`, `overlay:OpenUrlOverlay`, `overlay:AgentSignOverlay`, `widget:exec`, `widget:switch`, `widget:help-hints`, `config:[host]`, `config:[[sessions]]`, `config:[[plugins]]`, `config:sidebar.agents-share`, `config:sidebar.hosts`, `config:sidebar.hosts-refresh-secs`, `config:chrome.dim-unfocused`, `config:notifications.sound`, `config:[update]`, `config:update.check`, `config:defaults.lock-size`.

`frame:BELL` has none because no server sends it; a hub only passes on one from another machine.

## phux's own end-to-end tests

40 of 42 pass with the Blood client in the Rust UI's place, unchanged.

| Test | Result |
|---|---|
| `send_keys_e2e::send_submit_counts_events_before_a_tagged_pane_times_out` | pass |
| `failure_ux_e2e::enabled_builtin_reaches_the_command_palette` | pass |
| `failure_ux_e2e::enabling_builtin_reloads_the_attached_palette` | pass |
| `failure_ux_e2e::malformed_chord_keeps_detach_alive` | pass |
| `ask_e2e::a_question_asked_while_detached_is_shown_after_attach` | pass |
| `ask_e2e::c_a_q_shows_a_question_and_a_key_answers_it` | pass |
| `attach_roles_e2e::attach_take_seizes_and_attach_viewer_cannot_type` | pass |
| `clipboard_e2e::a_copy_reaches_the_attached_terminal_and_a_denied_paste_names_the_policy` | pass |
| `clipboard_e2e::an_allowed_paste_prints_what_the_attached_terminal_answers` | pass |
| `cursor_color_e2e::a_program_cursor_colour_reaches_the_host_and_detach_resets_it` | pass |
| `ending_signals_e2e::a_signal_right_after_the_entry_gives_the_terminal_back` | pass |
| `far_host_e2e::a_broken_link_is_made_again_and_the_attach_leaves_nothing_behind` | pass |
| `far_host_e2e::a_recording_goes_on_over_a_broken_link` | pass |
| `far_host_e2e::keys_lost_with_the_link_are_reported_and_not_sent_again` | pass |
| `far_host_e2e::a_revoked_token_ends_the_reconnect_at_once` | pass |
| `far_host_e2e::a_token_revoked_while_attached_ends_the_attach_and_says_so` | not run |
| `far_host_e2e::another_certificate_ends_the_reconnect_at_once` | pass |
| `far_host_e2e::a_wrong_token_or_certificate_never_attaches` | pass |
| `far_host_e2e::an_attach_works_after_one_that_was_killed` | pass |
| `far_host_e2e::a_key_goes_to_a_session_of_another_machine_and_back` | pass |
| `far_links_e2e::a_link_to_a_port_of_another_machine_opens_once_the_port_is_here` | pass |
| `far_links_e2e::a_pane_of_another_machine_signs_with_a_key_of_this_one_after_a_yes` | pass |
| `far_links_e2e::a_request_waits_for_an_agent_that_starts_late_and_is_refused_when_it_never_does` | not run |
| `far_links_e2e::no_agent_is_served_unasked_and_a_missing_one_holds_nothing_up` | pass |
| `far_links_e2e::the_process_that_serves_the_agent_fails_safely_and_ends_with_the_client` | pass |
| `far_ssh_e2e::a_changed_host_key_ends_the_reconnect_at_once` | pass |
| `fleet_sidebar_e2e::deferred_peer_sweep_still_describes_the_spaces_roster` | pass |
| `ghostty_theme_e2e::an_installed_ghostty_theme_paints_the_chrome` | pass |
| `notice_expiry_e2e::a_notice_expires_while_a_pane_keeps_printing` | pass |
| `open_url_e2e::a_panes_browser_asks_the_attached_client_and_falls_back_when_declined` | pass |
| `popup_e2e::a_popup_that_ends_at_once_shows_its_failure_and_lets_go_of_the_keys` | pass |
| `plugin_surfaces_e2e::palette_and_key_capture_the_same_invoking_selection` | pass |
| `plugin_surfaces_e2e::plugin_overlay_and_sidebar_section_drive_a_real_tui` | pass |
| `quic_restore_e2e::quic_attach_survives_a_layout_naming_a_dead_pane` | pass |
| `recorded_e2e::a_recording_is_what_the_terminal_showed` | pass |
| `recorded_e2e::a_key_marks_the_recording` | pass |
| `recorded_e2e::a_full_disk_ends_the_recording_and_not_the_attach` | pass |
| `recorded_e2e::a_client_that_crashes_gives_the_terminal_back_and_keeps_its_recording` | pass |
| `resize_e2e::attach_sizes_the_pane_to_the_viewport_minus_the_status_bar` | pass |
| `spatial_e2e::spatial_cli_persists_topology_and_preserves_attached_focus` | pass |
| `spatial_e2e::last_tiny_view_detach_restores_headless_geometry_and_keeps_the_shell` | pass |
| `update_notice_e2e::harness_attach_hides_a_stubbed_newer_release` | pass |

Not applicable:

- `automation_e2e::controller_client_e2e::watch_json_distinguishes_tui_cli_and_mcp`: expects the Rust client's own name; this client says bphux.
- `lifecycle_e2e::failure_ux_e2e::attaching_a_missing_session_names_phux_new`: `phux` refuses before it starts a client.
- `terminal_e2e::ending_signals_e2e::a_later_signal_leaves_in_order`: expects the questions the Rust client asks the terminal before it leaves.
- `terminal_e2e::ending_signals_e2e`: waits for the questions the Rust client asks the terminal on its way out; `blood-exits` sends this one the same signals.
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
