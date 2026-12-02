# The Rune client (clients/rune). Its workspace and lock are its own, so these
# are the only recipes that reach it; rune-build.yml runs the same lines.
[group('rune')]
[doc('Format check, clippy, tests and release-rule tests for the Rune client')]
rune-check: worktree-claim
    bash clients/rune/scripts/check.sh

[group('rune')]
[doc('Paint every review frame into DIR/<family>/, or only tests matching FILTER')]
rune-snap DIR FILTER="visual_review_frames": worktree-claim
    #!/usr/bin/env bash
    set -euo pipefail
    dir="$(mkdir -p "{{DIR}}" && cd "{{DIR}}" && pwd)"
    bash clients/rune/scripts/snap.sh "$dir" "{{FILTER}}"

[group('rune')]
[doc('Film the themes demo headless into clients/rune/demo/themes.mp4 (needs ffmpeg)')]
rune-demo: build
    bash clients/rune/scripts/demo.sh target/debug/phux

[group('rune')]
[doc("Advisories, licenses and sources over Rune's own lockfile")]
rune-deny:
    cargo-deny --manifest-path clients/rune/Cargo.toml --config clients/rune/deny.toml --locked check
