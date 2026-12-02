# The Rune client (clients/rune). Its workspace and lock are its own, so these
# are the only recipes that reach it; rune-build.yml runs the same lines.
[group('rune')]
[doc('Format check, clippy, tests and release-rule tests for the Rune client')]
rune-check: worktree-claim
    bash clients/rune/scripts/check.sh

# Each `*_visual_review_frames` test paints through Rune's real renderer;
# the harness (src/test_support/snap.rs) refuses a DIR inside the checkout.
[group('rune')]
[doc('Paint every review frame into absolute DIR/<family>/, or only tests matching FILTER')]
rune-snap DIR FILTER="visual_review_frames": worktree-claim
    #!/usr/bin/env bash
    set -euo pipefail
    [[ "{{DIR}}" == /* ]] || { echo "rune-snap: DIR must be absolute: {{DIR}}" >&2; exit 2; }
    cd clients/rune
    # A filter that names no test would paint nothing and pass.
    tests="$(cargo test --locked --lib -- --list "{{FILTER}}")"
    grep -q ': test$' <<<"$tests" || { echo "rune-snap: no test matches {{FILTER}}" >&2; exit 1; }
    # Never a production server's address or another run's preferences.
    unset $(compgen -e | grep -E '^(SIMCTL_CHILD_)?PHUX_')
    RUNE_SNAP_DIR="{{DIR}}" RUNE_PREFS_DIR="{{DIR}}/prefs" \
        cargo test --locked --lib "{{FILTER}}" -- --test-threads=1

# Claim a fresh DIR, paint every frame into it, then package and check it
# (src/test_support/review.rs). See clients/rune/VISUAL_REVIEW.md.
[group('rune')]
[doc('Paint and package a visual review bundle into a fresh absolute DIR outside the checkout')]
rune-review DIR: worktree-claim
    cd clients/rune && RUNE_REVIEW_DIR="{{DIR}}" cargo test --locked --lib --quiet test_support::review::claim_review_dir -- --exact
    {{just_executable()}} rune-snap "{{DIR}}"
    cd clients/rune && RUNE_REVIEW_DIR="{{DIR}}" cargo test --locked --lib --quiet test_support::review::package_review_dir -- --exact
    @echo "Evidence: {{DIR}}/index.html"
    @echo "NOT REVIEWED: complete {{DIR}}/judgments.md after inspecting before and after."

[group('rune')]
[doc('Film the themes demo headless into clients/rune/demo/themes.mp4 (needs ffmpeg)')]
rune-demo: build
    bash clients/rune/scripts/demo.sh target/debug/phux

[group('rune')]
[doc("Advisories, licenses and sources over Rune's own lockfile")]
rune-deny:
    cargo-deny --manifest-path clients/rune/Cargo.toml --config clients/rune/deny.toml --locked check
