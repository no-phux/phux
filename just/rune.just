# The Rune client (clients/rune). Its workspace and lock are its own, so these
# are the only recipes that reach it; the rune-host action runs rune-check's lines.
[group('rune')]
[doc('Format check, clippy, tests (code policy included) and release-rule tests for the Rune client')]
rune-check: worktree-claim
    #!/usr/bin/env bash
    set -euo pipefail
    cd clients/rune
    cargo fmt --all --check
    # The shipping build links opencode-view; plugin-ui and native-qualification are opt-in.
    cargo clippy --locked --all-targets -- -D warnings
    cargo clippy --locked --all-targets --all-features -- -D warnings
    # The opt-out build still compiles the feature-off seams.
    cargo check --locked --no-default-features
    # Rustdoc with warnings denied, matching root `just doc`.
    RUSTDOCFLAGS='-D warnings' cargo doc --locked --lib --no-deps --all-features
    # The packaging, release and iOS drivers (`cargo xtask`).
    cargo clippy --locked --all-targets --package xtask -- -D warnings
    cargo test --locked --all-features
    cargo test --locked --package xtask
    bun test scripts/notice-texts.test.ts

[group('rune')]
[doc('Replay desktop and phone views and native effects before GPU paint')]
ui-test: worktree-claim
    #!/usr/bin/env bash
    set -euo pipefail
    cd clients/rune
    cases=(
        test_support::ui_cycle::settings
        test_support::ui_cycle::phone_pages
        handset::tests::the_welcome_draws_in_place_of_the_terminal_with_no_saved_computer
        handset::tests::back_on_the_welcome_with_no_computer_leaves_the_app
        handset::tests::back_cancels_add_and_forget_without_leaving_the_computer_list
        handset::pairing::tests::handset_reviews_enrolls_and_retries_the_same_identity_after_save_failure
        desk::phone::lessons::tests::the_finger_walks_the_path_then_stops
        desk::phone::pad::tests::a_fast_drag_sends_more_for_the_same_travel
        desk::phone::pad::tests::a_finger_resting_out_repeats_until_it_comes_back_or_lifts
        desk::phone::pad::tests::a_slow_drag_sends_an_arrow_a_step
        desk::phone::pad::tests::a_stalled_tick_sends_a_burst_at_most
        desk::phone::runtime::ergonomics::ergonomics_pins_arrows_while_special_keys_scroll_and_honors_preferences
        desk::phone::runtime::navigation::render::accessory::behavior::revealed_native_pad_owns_the_drag_without_scrolling_and_releases_on_cancel
        desk::phone::runtime::ergonomics::tapping_the_pad_teaches_without_typing_and_a_round_trip_drag_stops_the_lesson
        desk::phone::runtime::navigation::dismiss::bottom::an_edited_rename_stays_under_a_downward_swipe
        desk::layout::zoom_tests::native::phone_session_return_ignores_a_reparented_conversation
        desk::layout::zoom_tests::native::desktop_session_return_ignores_a_reparented_conversation
        desk::phone::runtime::navigation::render::states::connection_states
        desk::phone::runtime::navigation::rune_host::rune_draws_the_controls_the_ios_host_draws_as_glass
        desk::phone::runtime::navigation::rune_host::rune_draws_a_held_rows_menu_and_escape_closes_it
        desk::phone::runtime::navigation::rune_host::a_paste_reads_the_system_clipboard_in_process
        desk::phone::runtime::navigation::rune_host::copies_and_links_are_left_to_rune_and_forwarded_links_open_there
        desk::phone::runtime::navigation::rune_host::the_terminal_holds_the_input_method_only_while_it_asks_for_a_keyboard
        desk::phone::runtime::navigation::rune_host::the_phone_rides_rune_s_keyboard_and_follows_the_system_lowering_it
        desk::phone::runtime::navigation::rune_host::back_closes_what_is_open_and_otherwise_leaves_without_typing
        desk::phone::runtime::navigation::rune_host::the_phone_stays_inside_the_systems_bars
        desk::shown::reconnect::a_reconnect_to_the_same_server_never_takes_the_terminal_off_screen
        desk::phone::runtime::navigation::galaxy_action_closes_navigation_and_opens_the_galaxy
        desk::phone::runtime::navigation::settings_action_closes_navigation_and_opens_settings_not_command_search
        desk::phone::runtime::navigation::review::closing_from_actions_confirms_the_exact_pane_and_cancel_sends_no_close
        desk::resources::tests::closing::undo::undo_is_offered_for_the_whole_time_limit
        desk::phone::runtime::navigation::feedback::no_match_feedback_stays_concise_without_changing_the_search_or_terminal
        test_support::ui_cycle::native_menu
        desk::phone::runtime::navigation::organize::native::native_menu_navigation_and_inactive_round_trips_revoke_the_old_answer
        desk::phone::runtime::navigation::organize::native::native_menu_reconnect_and_replacement_revoke_the_old_answer
        desk::phone::runtime::navigation::organize::native::native_menu_checks_live_transport_before_the_next_poll
        desk::phone::runtime::navigation::organize::native::native_menu_rejects_changed_client_epoch_server_and_target_identity
        desk::phone::runtime::navigation::organize::native::native_menu_rejects_unoffered_verbs_without_consuming_the_request
        desk::phone::runtime::navigation::organize::native::native_menu_can_dismiss_without_selection_and_a_new_hold_gets_new_identity
        desk::phone::runtime::navigation::organize::native::native_menu_preserves_a_satellite_panes_open_only_offer
        desk::phone::runtime::navigation::organize::native::native_menu_close_after_visual_dismissal_still_names_the_original_pane
        desk::phone::runtime::navigation::organize::a_late_native_menu_pick_cannot_consume_a_newer_menu
        desk::phone::runtime::navigation::organize::the_native_host_opens_the_systems_menu_once_and_runs_its_pick
        ui::overlay::tests::ui_cycle_overlays
        ui::gallery_tests::sheets::ui_cycle_sheets
        ui::gallery_tests::palette::ui_cycle_palette
        ui::tabs::finder::tests::find_an_offscreen_tab_by_name_or_number_without_creating_anything
        ui::tabs::finder::tests::numbers_are_exact_and_shared_labels_are_not_search_terms
        ui::tabs::finder::tests::up_from_the_first_row_reaches_the_last_tab_beyond_the_general_cap
        ui::tabs::finder::tests::a_disappearing_search_result_cannot_activate_its_replacement
        ui::tabs::preview_tests::a_resting_pointer_previews_its_tab_and_the_next_one_at_once
        ui::tabs::preview_tests::a_replacement_tab_cannot_inherit_the_pending_preview
        ui::tabs::preview_tests::a_press_sends_the_preview_away_until_the_pointer_leaves
        ui::tabs::preview_tests::under_reduce_motion_it_comes_and_goes_whole
        ui::tabs::preview_tests::no_preview_comes_once_previews_are_switched_off
        ui::onboarding::tests::ui_cycle_onboarding
        features::opencode::tests::on::a_shown_pane_asks_once_and_says_it_is_looking
        features::opencode::tests::on::a_denied_request_says_what_access_it_needs
        features::opencode::tests::on::phone::a_phone_opens_the_timeline_from_its_sessions_row
        features::opencode::tests::on::phone::a_phone_follows_the_live_connection_without_a_terminal_view
        ui::overlay::tests::help::find_keyboard_help_follows_focus_and_dismisses_without_terminal_input
        ui::overlay::tests::help::find_pointer_help_waits_for_the_upstream_six_hundred_milliseconds
        desk::phone::runtime::composer::toasts::phone_toast_dismiss_preserves_draft_and_advances_the_existing_queue
        desk::phone::runtime::composer::multiline_draft_requires_a_separate_confirmation_and_cancel_keeps_it
        desk::resources::tests::typed::lines::document_paragraphs_preserve_wrapping_crlf_and_copy_bytes
        desk::resources::tests::native::native_document_labels_distinguish_pending_empty_invalid_and_unavailable
        desk::input::echo::tests::typing_on_another_machine_draws_before_its_echo
        grid::budget::a_screen_reader_reads_the_screen_as_one_read_only_text_area
        desk::phone::runtime::navigation::switcher::cache::a_reconnect_keeps_the_preview_or_offers_the_list_when_the_session_is_gone
        desk::phone::runtime::navigation::switcher::cache::a_failed_read_says_so_and_a_session_without_panes_never_waits
        desk::phone::runtime::composer::pending_composer_feedback_keeps_a_newer_draft_after_the_old_receipt
        desk::input::runtime::find_clipboard_commands_cannot_escape_to_the_terminal
        desk::input::runtime::a_cancelled_selection_drag_copies_nothing
        desk::input::runtime::a_paste_needs_the_epoch_of_the_displayed_pane
        desk::input::runtime::a_paste_refused_behind_an_unresolved_one_is_not_reported_sent
        desk::phone::spatial::tests::touch::a_hold_on_a_url_copies_it_with_its_scheme
        desk::phone::spatial::tests::touch::a_tap_brings_the_keyboard_back_or_clicks_a_tracking_program
        desk::phone::spatial::tests::touch::reconnect_releases_selection_and_program_holds_once_without_copying
        ui::questions::phone_tests::form::acp_form_fixture_choices_draft_and_final_controls_keep_ownership
        ui::questions::phone_tests::form::held_actions::desktop_available_acp_submit_and_cancel_send_one_native_answer
        ui::tile::tests::declared_tools_and_resource_kinds_have_honest_fallbacks
        test_support::review::matrix_tests::each_matrix_keeps_its_size_and_exporter
        test_support::review::matrix_tests::opencode_launch_matrix_keeps_its_size_and_exporter
        features::opencode::tests::on::launch::intent::palette_intent
        features::opencode::tests::on::phone::a_phones_parent_fallback_is_a_touch_target_and_opens_it
        features::opencode::tests::on::phone::a_phone_hides_the_terminal_keyboard_on_the_timeline_and_restores_it_on_return
        features::opencode::native_fields::tests::navigation::native_back_from_focused_prompt_opens_sessions_and_retires_its_input
        features::opencode::native_fields::tests::navigation::native_more_and_switch_entry_share_the_focused_prompt_admission
        features::opencode::native_fields::tests::navigation::feature_retirement_cancels_composition_and_keeps_the_committed_draft
        features::opencode::native_fields::tests::navigation::higher_foreground_owners_still_block_native_back_and_switch_entry
        features::opencode::native_fields::tests::navigation::native_back_cancels_composition_and_keeps_the_committed_draft
        features::opencode::native_fields::tests::navigation::permission_and_custom_question_docks_never_obtain_the_prompt_exception
        features::opencode::native_fields::tests::navigation::acp_takeover_does_not_obtain_the_prompt_exception
        features::opencode::native_fields::tests::navigation::unqualified_feature_field_is_not_admitted_as_the_prompt
        features::opencode::native_fields::tests::navigation::read_only_front_falls_back_to_the_normal_none_navigation_path
        features::opencode::native_fields::tests::navigation::done_then_back_still_takes_the_existing_unblocked_path
    )
    expected=96
    if [[ $OSTYPE == darwin* || $OSTYPE == linux* ]]; then
        cases+=(
            features::plugins::tests::sections_and_widgets_draw_in_the_window
            features::plugins::ui::on::tests::prompt::the_prompt_lists_what_it_asks_for_and_denies_by_default
            features::lua::tests::a_lua_key_runs_its_action_and_the_pick_is_the_window_sheet
        )
        expected=99
    fi
    # One invocation. libtest accepts missing names and even zero matches.
    [[ ${#cases[@]} == "$expected" ]] || { echo "ui-test: expected $expected cases" >&2; exit 1; }
    result=$(cargo test --locked --all-features --lib -- --exact --test-threads=2 "${cases[@]}") || { echo "$result"; exit 1; }
    echo "$result"
    [[ "$result" == *"test result: ok. ${#cases[@]} passed;"* ]]

# Each `*_visual_review_frames` test paints through Rune's real renderer;
# the harness (src/test_support/snap.rs) refuses a DIR inside the checkout.
[group('rune')]
[doc('Paint every review frame into absolute DIR/<family>/, or only tests matching FILTER')]
rune-snap DIR FILTER="visual_review_frames": worktree-claim
    #!/usr/bin/env bash
    set -euo pipefail
    [[ "{{DIR}}" == /* ]] || { echo "rune-snap: DIR must be absolute: {{DIR}}" >&2; exit 2; }
    cd clients/rune
    # All features, as rune-check tests: the opencode-view and plugin-ui galleries paint too.
    # A filter that names no test would paint nothing and pass.
    tests="$(cargo test --locked --all-features --lib -- --list "{{FILTER}}")"
    grep -q ': test$' <<<"$tests" || { echo "rune-snap: no test matches {{FILTER}}" >&2; exit 1; }
    # Never a production server's address or another run's preferences.
    unset $(compgen -e | grep -E '^(SIMCTL_CHILD_)?PHUX_')
    RUNE_SNAP_DIR="{{DIR}}" RUNE_PREFS_DIR="{{DIR}}/prefs" \
        cargo test --locked --all-features --lib "{{FILTER}}" -- --test-threads=1

# Claim a fresh DIR, paint every frame into it, then package and check it
# (src/test_support/review.rs). See clients/rune/VISUAL_REVIEW.md.
[group('rune')]
[doc('Paint and package a visual review bundle into a fresh absolute DIR outside the checkout')]
rune-review DIR: worktree-claim
    cd clients/rune && RUNE_REVIEW_DIR="{{DIR}}" cargo test --locked --all-features --lib --quiet test_support::review::claim_review_dir -- --exact
    {{just_executable()}} rune-snap "{{DIR}}"
    cd clients/rune && RUNE_REVIEW_DIR="{{DIR}}" cargo test --locked --all-features --lib --quiet test_support::review::package_review_dir -- --exact
    @echo "Evidence: {{DIR}}/index.html"
    @echo "NOT REVIEWED: complete {{DIR}}/judgments.md after inspecting before and after."

# The motion gate (clients/rune/src/motion_gate.rs): the window driven as a
# person and a server drive it, every frame read for a pop, jump, flicker,
# snap or spring that never settles. Seconds, not minutes: run it after
# every change to how something moves.
[group('rune')]
[doc('Run the motion gate, every cell or those matching CELL, and print each finding')]
rune-motion CELL="": worktree-claim
    #!/usr/bin/env bash
    set -euo pipefail
    cd clients/rune
    for v in $(env | grep -oE '^(SIMCTL_CHILD_)?PHUX_[A-Za-z0-9_]*' || true); do unset "$v"; done
    out="$(mktemp -d)/motion-gate"
    status=0
    # The phone cells' frames are held to a 120 Hz budget (`src/motion_gate/times.rs`).
    MOTION_GATE="{{CELL}}" MOTION_GATE_OUT="$out" MOTION_GATE_BUDGET=1 \
        cargo test --locked --lib --quiet motion_gate::motion_gate >/dev/null 2>&1 || status=$?
    if [[ -s "$out.times" ]]; then sort -k 12 "$out.times"; fi
    if [[ -s "$out" ]]; then cat "$out"; else
        echo "rune-motion: the gate did not run; cargo test --lib motion_gate::motion_gate shows why" >&2
        exit 1
    fi
    exit $status

# The motion gate's frame times as a gate (clients/rune/MOTION.md): cells one
# at a time, built optimized (the motion-budget profile), each desktop cell's
# p95 frame within a 120 Hz budget and no more
# than one frame in fifty past twice it. A line a cell; exits non-zero
# naming each cell over its budget.
[group('rune')]
[doc('Hold the desktop motion-gate cells matching CELL to a 120 Hz frame budget, one cell at a time')]
rune-motion-budget CELL="": worktree-claim
    #!/usr/bin/env bash
    set -euo pipefail
    cd clients/rune
    for v in $(env | grep -oE '^(SIMCTL_CHILD_)?PHUX_[A-Za-z0-9_]*' || true); do unset "$v"; done
    # Frame times are thread CPU time, which a machine busier than its cores
    # still slows (shared caches, clock speed). Say so rather than judge.
    load="$( (cut -d' ' -f1 /proc/loadavg 2>/dev/null || sysctl -n vm.loadavg | tr -d '{}' | awk '{print $1}') )"
    cores="$(getconf _NPROCESSORS_ONLN)"
    if awk -v l="$load" -v c="$cores" 'BEGIN { exit !(l > c) }'; then
        echo "rune-motion-budget: load $load on $cores cores; frame times would measure the machine, not the frames" >&2
        exit 3
    fi
    out="$(mktemp -d)/motion-gate"
    status=0
    MOTION_GATE="{{CELL}}" MOTION_GATE_OUT="$out" MOTION_GATE_TIMES=strict \
        cargo test --locked --profile motion-budget --lib --quiet motion_gate::motion_gate >/dev/null 2>&1 || status=$?
    [[ -s "$out.times" ]] || { echo "rune-motion-budget: the gate did not run; cargo test --profile motion-budget --lib motion_gate::motion_gate shows why" >&2; exit 1; }
    grep -v '  phone/' "$out.times" | sort -k 12 || true
    if [[ $status -ne 0 ]]; then
        if grep -q 'OVER BUDGET' "$out.times"; then
            echo "rune-motion-budget: $(grep -c 'OVER BUDGET' "$out.times") cell(s) over the frame budget" >&2
        elif [[ -s "$out" ]]; then cat "$out"; fi
    fi
    exit $status

# Launch to an interactive terminal (clients/rune/src/perf/launch.rs): an
# optimized phux-rune launched headless RUNS times against a fresh
# same-source server, each mark's median printed and written to
# OUT/launch.json, gated on clients/rune/launch-budget.toml.
[group('rune')]
[doc('Time Rune from launch to an interactive terminal, RUNS times, and fail past launch-budget.toml')]
rune-launch RUNS="10" OUT="": worktree-claim
    #!/usr/bin/env bash
    set -euo pipefail
    for v in $(env | grep -oE '^(SIMCTL_CHILD_)?PHUX_[A-Za-z0-9_]*' || true); do unset "$v"; done
    cargo build --locked --quiet -p phux
    phux="$PWD/target/debug/phux"
    cd clients/rune
    cargo build --locked --quiet --release --bin phux-rune
    # Launch times are wall time: on a machine busier than its cores they
    # measure the machine. Say so rather than judge.
    load="$( (cut -d' ' -f1 /proc/loadavg 2>/dev/null || sysctl -n vm.loadavg | tr -d '{}' | awk '{print $1}') )"
    cores="$(getconf _NPROCESSORS_ONLN)"
    if awk -v l="$load" -v c="$cores" 'BEGIN { exit !(l > c) }'; then
        echo "rune-launch: load $load on $cores cores; launch times would measure the machine" >&2
        exit 3
    fi
    out="{{OUT}}"
    [[ -n "$out" ]] || out="$(mktemp -d)/rune-launch"
    cargo xtask launch "$PWD/target/release/phux-rune" "$phux" "{{RUNS}}" "$out"
    echo "rune-launch: $out/launch.json"

# Each cell's frames as the app paints them, the ones that changed, four to
# a row: DIR/<cell>.png and DIR/<cell>.txt (each frame's number and time).
[group('rune')]
[doc('Film the motion gate cells matching CELL into contact sheets under absolute DIR; CROP=x,y,w,h points films a region at full size')]
rune-film DIR CELL="" CROP="": worktree-claim
    #!/usr/bin/env bash
    set -euo pipefail
    [[ "{{DIR}}" == /* ]] || { echo "rune-film: DIR must be absolute: {{DIR}}" >&2; exit 2; }
    cd clients/rune
    for v in $(env | grep -oE '^(SIMCTL_CHILD_)?PHUX_[A-Za-z0-9_]*' || true); do unset "$v"; done
    [[ -z "{{CROP}}" ]] || export RUNE_FILM_CROP="{{CROP}}"
    # Only what this run filmed: DIR may hold an earlier run's films.
    stamp=$(mktemp); trap 'command rm -f "$stamp"' EXIT
    # The gate fails on its findings and still films them.
    MOTION_GATE="{{CELL}}" RUNE_FILM="{{CELL}}" RUNE_FILM_DIR="{{DIR}}" \
        cargo test --locked --lib --quiet motion_gate::motion_gate >/dev/null 2>&1 || true
    films=$(find "{{DIR}}" -maxdepth 1 -name '*.png' -newer "$stamp" 2>/dev/null | sort)
    [[ -n "$films" ]] || { echo "rune-film: nothing filmed; cargo test --lib motion_gate::motion_gate shows why" >&2; exit 1; }
    echo "$films"

[group('rune')]
[doc('Film the themes demo headless into clients/rune/demo/themes.mp4 (needs ffmpeg)')]
rune-demo: build
    cd clients/rune && cargo xtask demo ../../target/debug/phux

[group('rune')]
[doc("Advisories, licenses and sources over Rune's own lockfile")]
rune-deny:
    cargo-deny --manifest-path clients/rune/Cargo.toml --config clients/rune/deny.toml --locked check

# Builds, signs and publishes to the permanent page, then installs over the
# phone's existing pairing (clients/rune/ios/DELIVERY.md). ARGS: --rev REV,
# watch, install-watch [MINUTES], uninstall-watch.
[group('rune')]
[doc('Put the newest green main (or --rev REV) on the registered iPhone')]
phone *ARGS:
    clients/rune/ios/phone.sh {{ARGS}}
