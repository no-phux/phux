# The phone apps (clients/rune). Its workspace and lock are its own, so these
# are the only recipes that reach it; the rune-host action runs rune-lint's and rune-test's lines.
[group('rune')]
[doc('Lint and test the phone client')]
rune-check: rune-lint rune-test

[group('rune')]
[doc('Format check, clippy and rustdoc for the phone client')]
rune-lint: worktree-claim
    #!/usr/bin/env bash
    set -euo pipefail
    cd clients/rune
    cargo fmt --all --check
    # The iOS and Android drivers (`cargo xtask`).
    cargo clippy --locked --all-targets --package xtask -- -D warnings
    cargo clippy --locked --all-targets --package phux-rune-ios -- -D warnings

[group('rune')]
[doc('Tests (code policy included) for the phone client')]
rune-test: worktree-claim
    #!/usr/bin/env bash
    set -euo pipefail
    cd clients/rune
    cargo test --locked --package phux-rune-ios
    cargo test --locked --package xtask
    bun test scripts/notice-texts.test.ts

[group('rune')]
[doc("Advisories, licenses and sources over the phone apps' own lockfile")]
rune-deny:
    cargo-deny --manifest-path clients/rune/Cargo.toml --config clients/rune/deny.toml --locked check

# Builds, signs and publishes to the permanent page, then installs over the
# phone's existing pairing (clients/rune/ios/DELIVERY.md). ARGS: local, --rev REV,
# watch, install-watch [MINUTES], uninstall-watch.
[group('rune')]
[doc('Deliver to the registered iPhone; use "local" to qualify main on this Mac')]
phone *ARGS:
    clients/rune/ios/phone.sh {{ARGS}}
