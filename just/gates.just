# Gates. Each ci.yml lane job runs one recipe from here or a sibling file;
# `just check` runs the lanes your diff needs through those same recipes
# (tools/src/routing/plan.ts maps lanes to recipes). There is no run-everything
# recipe: route, then run what the route says.


# Run the ci.yml lanes this checkout's changes need, against origin/main.
[group('gates')]
[doc('Run exactly the CI lanes your changes need, through the same recipes CI runs.')]
check *ARGS: worktree-claim
    bun tools/main.ts check {{ARGS}}


# Check the crate dependency direction without resolving or compiling dependencies.
[group('gates')]
crate-layers-check:
    bun tools/main.ts crate-layers-check


# Small pure-Rust loop: no Zig, Node, nextest, or browser tools.
[group('gates')]
core-check: (doctor "core") (crate-check "phux-core")


# One crate's gate; optional test features (e.g. phux-vt kitty).
[group('gates')]
crate-check PACKAGE FEATURES="": worktree-claim
    #!/usr/bin/env bash
    set -euo pipefail
    args=(--locked -p "{{PACKAGE}}")
    if [[ -n "{{FEATURES}}" ]]; then args+=(--features "{{FEATURES}}"); fi
    cargo fmt --all -- --check
    cargo clippy "${args[@]}" --all-targets -- -D warnings
    RUSTDOCFLAGS='-D warnings' cargo doc "${args[@]}" --no-deps
    {{AUTO_SPAWN_BACKSTOP}} cargo test "${args[@]}"


# The `guards` lane: compile-free repository contracts, on every change.
[group('gates')]
[doc('Compile-free contracts: workflows, shell, tools, docs, installers, pins.')]
guards: brand-check shellcheck tools-check docs-check install-surface-check
    actionlint .github/workflows/*.yml
    bun tools/main.ts design-gen --check
    bun tools/main.ts runtime-wire-gen --check
    bun tools/main.ts file-tokens-check --merge-base origin/main
    bun tools/main.ts lint-debt
    bun tools/main.ts lint-debt --merge-base origin/main
    bash packaging/test-release-cpu-baselines.sh


# The `lint` lane. Clippy and rustdoc see all features; the compile checks
# catch opt-out builds that workspace feature unification masks.
[group('gates')]
[doc('Format, clippy, rustdoc, deny, and feature-boundary checks.')]
rust-lint: worktree-claim rust-lint-clippy rust-lint-builds


# The two halves of `rust-lint`, which CI runs side by side.
[group('gates')]
[private]
rust-lint-clippy: worktree-claim fmt-check lint deny


[group('gates')]
[private]
rust-lint-builds: worktree-claim doc
    bun tools/main.ts build-features-check
    cargo check --locked -p phux-client -p phux-mcp --all-targets --no-default-features --features phux-client/testkit
    cargo check --locked -p phux --no-default-features --bin phux
    # As a release builds it: some modules are there only with debug assertions.
    cargo check --locked -p phux-server --features line2 --config profile.dev.package.phux-server.debug-assertions=false
    bun tools/main.ts ghostty-pin


# The binding crate with the mobile artifact's exact features (ADR-0135). Each
# test in a process of its own: a server that one of them starts holds, until it
# runs, the ports that another has open and wants to close.
[group('gates')]
[private]
binding-uniffi-test: old-phux
    {{AUTO_SPAWN_BACKSTOP}} cargo nextest run --locked -p phux-client-ffi --no-default-features --features uniffi --lib


# One agent integration's type, unit, packed-artifact, and audit gates.
[group('gates')]
integration-check PACKAGE: worktree-claim
    #!/usr/bin/env bash
    set -euo pipefail
    case "{{PACKAGE}}" in runtime|opencode-v2|opencode-rune|omp|pi|pi-roam|claude|grok|muse|minimal) ;; *) echo 'choose runtime, opencode-v2, opencode-rune, omp, pi, pi-roam, claude, grok, muse, or minimal' >&2; exit 2 ;; esac
    bun tools/main.ts doctor integrations
    # Incidental install audits are off; the explicit audit inside each
    # package's gates script still runs.
    export npm_config_audit=false npm_config_fund=false
    case "{{PACKAGE}}" in
        omp) cd integrations/omp; bun install --frozen-lockfile; bun run gates ;;
        opencode-v2) cd integrations/opencode-v2; bun install --frozen-lockfile; bun run gates ;;
        grok) node --test integrations/grok/test/package.test.mjs ;;
        muse) npm --prefix integrations/muse run gates ;;
        minimal) cd integrations/minimal; bun test ;;
        opencode-rune) npm --prefix integrations/opencode-rune run gates ;;
        pi)
            npm --prefix integrations/runtime ci
            npm --prefix integrations/runtime run build
            npm --prefix integrations/pi ci
            npm --prefix integrations/pi run gates
            ;;
        *) npm --prefix "integrations/{{PACKAGE}}" ci; npm --prefix "integrations/{{PACKAGE}}" run gates ;;
    esac


# The `integrations` lane: every package, the shared runtime, and the voice bridge.
[group('gates')]
[doc('Every agent integration, including the shared runtime and the Hex iOS bridge.')]
agent-integrations-check: (integration-check "runtime") (integration-check "opencode-v2") (integration-check "omp") (integration-check "pi") (integration-check "pi-roam") (integration-check "claude") (integration-check "grok") (integration-check "muse") (integration-check "opencode-rune") (integration-check "minimal")
    cd tools && bun test src/integrations/hex-ios.test.ts


# Format every Rust file in place.
[group('gates')]
fmt: worktree-claim
    cargo fmt --all


[group('gates')]
[private]
fmt-check:
    cargo fmt --all -- --check


# Clippy with warnings denied. The bar.
[group('gates')]
lint: worktree-claim
    cargo clippy --workspace --all-targets --all-features -- -D warnings


# Build rustdoc with warnings denied.
[group('gates')]
doc:
    RUSTDOCFLAGS='-D warnings' cargo doc --workspace --no-deps --all-features


# Dependency hygiene: licenses, advisories, bans.
[group('gates')]
deny:
    cargo deny check


# Shell scripts at warning severity: the examples carry deliberate info-level
# nits (sourced libs shellcheck cannot follow) that are correct as written.
[group('gates')]
shellcheck:
    shellcheck --severity=warning .agents/lib/phux-agent.sh dev/*.sh dev/lib/*.sh install/*.sh install/lib/*.sh packaging/*.sh packaging/skills/*.sh scripts/*.sh \
      clients/rune/upstream/*.sh clients/phux-web/scripts/*.sh \
      examples/agents/*.sh examples/agents/tests/*.sh \
      plugins/*/scripts/*.sh


# The tools package (build and CI logic, ADR-0184): format, types, lint, tests.
# Its tests hold the routing table, the lane plan, and the workflow policy.
[group('gates')]
tools-check:
    cd tools && bun install --frozen-lockfile && bun run check


# Check documentation links, commands, crate maps, code citations, and llms.txt.
# Its fixtures are tools/src/docs/*.test.ts, which tools-check runs.
[group('gates')]
docs-check *ARGS:
    bun tools/main.ts docs-check {{ARGS}}


# Regenerate docs/reference/ from the compiled binary after CLI changes.
[group('gates')]
[doc('Regenerate reference pages from the CLI, config, action, and app-key catalogs.')]
docs-gen:
    cargo run -q -p phux --bin phux -- gen-reference-docs
    # docs/reference/app-keys.md, from the desktop app's command table.
    cd clients/rune && RUNE_APP_KEYS_BLESS=1 cargo test -q --locked --lib app_keys_reference_is_current


# Regenerate the design-token exports after editing crates/phux-design/tokens/src
# (`--check` refuses drift; guards runs it).
[group('gates')]
[doc('Regenerate the design-token exports from crates/phux-design/tokens/src.')]
design-gen *ARGS:
    bun tools/main.ts design-gen {{ARGS}}


[group('gates')]
[private]
install-surface-check:
    bash install/test.sh


# Lease this worktree to the running agent session, or refuse (exit 3) when
# another live session holds it (tools/src/dev/lease.ts). Human shells
# and CI are never checked. tools/src/dev/lease.test.ts holds the list
# of recipes that depend on it.
[private]
worktree-claim:
    @bun tools/main.ts worktree-lease claim


# The released phux 1.x that the old client is tested against. It is
# downloaded once and checked before every run; no test downloads anything.
[private]
old-phux:
    @bun tools/main.ts old-phux >/dev/null


# After a long run (`test`, `e2e`): fail (exit 3) when HEAD moved or the lease
# changed hands since the claim, so a straddled run is not a green.
[private]
worktree-verify CALLER:
    @bun tools/main.ts worktree-lease verify "{{CALLER}}"


# Drop this agent session's worktree lease when handing the worktree on.
[group('setup')]
[doc("Release this agent session's worktree lease for the next session.")]
worktree-release:
    @bun tools/main.ts worktree-lease release worktree-release


# Reclaim disk from idle linked worktrees (tools/src/dev/prune.ts): remove
# clean ones whose pushed branch is merged, prune build output from the rest.
[group('setup')]
[doc('Prune idle worktrees (dry run; --apply acts, --outputs-only keeps every worktree).')]
worktree-prune *ARGS:
    @bun tools/main.ts worktree-prune {{ARGS}}

# Verify committed branding without accessing the private source library.
# Its tests are tools/src/brand/*.test.ts, which tools-check runs.
[group('gates')]
brand-check:
    bun tools/main.ts brand check

# Install an explicitly checksummed approved release (or roll back to one).
[positional-arguments]
brand-sync ARCHIVE SHA256:
    bun tools/main.ts brand sync --archive "$1" --sha256 "$2"

# Restore the current release pin from the public brand archive.
brand-restore:
    bun tools/main.ts brand restore
