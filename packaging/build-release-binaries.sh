#!/usr/bin/env bash
# Build distributable CLI binaries on phux's Blood engine (blood/README.md), with an explicit
# Rust CPU floor. tools/src/dev/blood.ts sets the engine's, and blood/ghostty/baseline.sh checks it.
# GHOSTTY_DIR names an engine already built, for a system whose clang is too old to build it.
set -euo pipefail
# shellcheck source=dev/lib/output.sh
source "$(dirname "${BASH_SOURCE[0]}")/../dev/lib/output.sh"

target="${1:?usage: build-release-binaries.sh <target>}"
case "$target" in
  x86_64-unknown-linux-gnu)
    rust_cpu=x86-64
    rustflags='-C target-cpu=x86-64 -C link-arg=-fuse-ld=mold'
    ;;
  aarch64-unknown-linux-gnu)
    rust_cpu=generic
    rustflags='-C target-cpu=generic -C link-arg=-fuse-ld=mold'
    ;;
  aarch64-apple-darwin)
    rust_cpu=apple-m1
    rustflags='-C target-cpu=apple-m1'
    ;;
  *)
    phux_error "no portable release CPU baseline for $target"
    exit 2
    ;;
esac

export RUSTFLAGS="$rustflags"
# The Rust bindings read these before GHOSTTY_DIR, and would build libghostty.
unset GHOSTTY_SOURCE_DIR GHOSTTY_LIB_DIR GHOSTTY_INCLUDE_DIR
if [[ -z ${GHOSTTY_DIR:-} ]]; then
  tools="$(dirname "${BASH_SOURCE[0]}")/../tools/main.ts"
  GHOSTTY_DIR="$(bun "$tools" blood-engine "${XDG_CACHE_HOME:-$HOME/.cache}/phux/blood")"
fi
export GHOSTTY_DIR
# Marks a distributed artifact (phux_config::instance::BuildKind::Release). A
# stamped server only hot-swaps into another stamped build, so a dev or
# local build copied over the installed binary can never replace it.
export PHUX_RELEASE_ARTIFACT=1
# A locally packaged hotfix can be ahead of its channel's published build. Give
# the CLI recent ancestry without requiring Git on the installed machine.
# --first-parent: BLOOD merges main, whose commits its channel never publishes.
if [[ ${PHUX_BUILD_CHANNEL:-stable} != stable ]]; then
  PHUX_BUILD_ANCESTORS=$(git rev-list --first-parent --max-count=512 --skip=1 "${PHUX_BUILD_SHA:?missing the $PHUX_BUILD_CHANNEL commit}")
  export PHUX_BUILD_ANCESTORS
fi
phux_info "release CPU baseline: target=$target rust=$rust_cpu engine=$(basename "$GHOSTTY_DIR")"
receipt=target/release/.phux-cpu-baseline
rm -f -- "$receipt"
cargo build --locked --release --bin phux --bin phux-mcp
printf '%s rust=%s engine=blood\n' "$target" "$rust_cpu" \
  > "$receipt"
