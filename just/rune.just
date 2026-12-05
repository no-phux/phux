# The Rune client (clients/rune). Its workspace and lock are its own, so these
# are the only recipes that reach it; the rune-host action runs rune-check's lines.
[group('rune')]
[doc('Format check, clippy, tests (code policy included) and release-rule tests for the Rune client')]
rune-check: worktree-claim
    #!/usr/bin/env bash
    set -euo pipefail
    cd clients/rune
    cargo fmt --all --check
    # The shipping build has no optional features; opencode-view and plugin-ui are.
    cargo clippy --locked --all-targets -- -D warnings
    cargo clippy --locked --all-targets --all-features -- -D warnings
    # The packaging, release and iOS drivers (`cargo xtask`).
    cargo clippy --locked --all-targets --package xtask -- -D warnings
    cargo test --locked --all-features
    cargo test --locked --package xtask
    bun test scripts/notice-texts.test.ts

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
    cd clients/rune && RUNE_REVIEW_DIR="{{DIR}}" cargo test --locked --lib --quiet test_support::review::claim_review_dir -- --exact
    {{just_executable()}} rune-snap "{{DIR}}"
    cd clients/rune && RUNE_REVIEW_DIR="{{DIR}}" cargo test --locked --lib --quiet test_support::review::package_review_dir -- --exact
    @echo "Evidence: {{DIR}}/index.html"
    @echo "NOT REVIEWED: complete {{DIR}}/judgments.md after inspecting before and after."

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
