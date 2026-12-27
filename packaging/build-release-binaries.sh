#!/usr/bin/env bash
# Build distributable CLI binaries on phux's Blood engine (blood/engine/README.md), with an explicit
# Rust CPU floor. tools/src/dev/blood.ts sets the engine's, and packaging/check-engine-baseline.sh checks it.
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
    # The engine needs it (tools/src/dev/blood.ts), so phux says so too.
    export MACOSX_DEPLOYMENT_TARGET=14.4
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
if [[ $target == *-apple-darwin ]]; then
  bash "$(dirname "${BASH_SOURCE[0]}")/check-binary-portability.sh" "$GHOSTTY_DIR/lib/libghostty-vt.a"
fi
# Marks a distributed artifact (phux_config::instance::BuildKind::Release). A
# stamped server only hot-swaps into another stamped build, so a dev or
# local build copied over the installed binary can never replace it.
export PHUX_RELEASE_ARTIFACT=1
# A locally packaged hotfix can be ahead of its channel's published build. Give
# the CLI recent ancestry without requiring Git on the installed machine.
# --first-parent: BLOOD merges main, whose commits its channel never publishes.
# The blood channel attaches with the terminal client in blood/client, which phux carries inside its
# own executable: the archive's members, and so the installer and every updater, stay as they are.
# An engine built elsewhere brings it along.
features=()
if [[ ${PHUX_BUILD_CHANNEL:-stable} == blood ]]; then
  # It ships with each push. A numbered release takes the time for whole-program optimization. Without
  # it a flood took the same processor time on both servers, and a typed key the same delay, within the noise.
  export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
  PHUX_BLOOD_CLIENT="${PHUX_BLOOD_CLIENT:-$GHOSTTY_DIR/bin/bphux}"
  if [[ ! -f $PHUX_BLOOD_CLIENT ]]; then
    PHUX_BLOOD_CLIENT="$PWD/target/blood/release/bphux"
    bun "$(dirname "${BASH_SOURCE[0]}")/../tools/main.ts" blood-client \
      "${XDG_CACHE_HOME:-$HOME/.cache}/phux/blood" "$PHUX_BLOOD_CLIENT"
  fi
  bash "$(dirname "${BASH_SOURCE[0]}")/check-binary-portability.sh" "$PHUX_BLOOD_CLIENT"
  export PHUX_BLOOD_CLIENT
  # The 2.0 server too. Which one a person gets is `DEFAULT_SOCKET` (crates/phux-config-core).
  # phux is a tenth larger for it. That is accepted while both servers are in it, and ends when 1.x is deleted.
  features=(--features phux/line2)
else
  unset PHUX_BLOOD_CLIENT
fi
phux_info "release CPU baseline: target=$target rust=$rust_cpu engine=$(basename "$GHOSTTY_DIR")"
receipt=target/release/.phux-cpu-baseline
rm -f -- "$receipt"
# The mold of Ubuntu 22.04 takes --strip-debug for --strip-all, and a crash report would name no function.
# So it strips nothing, and binutils takes the debug information out.
[[ $target != *-linux-gnu ]] || export CARGO_PROFILE_RELEASE_STRIP=none
# An empty array counts as unset in the bash of macOS.
cargo build --locked --release --bin phux ${features[@]+"${features[@]}"}
[[ $target != *-linux-gnu ]] || strip --strip-debug target/release/phux
if [[ ${PHUX_BUILD_CHANNEL:-stable} != stable ]]; then
  bun "$(dirname "${BASH_SOURCE[0]}")/../tools/main.ts" build-name target/release/phux \
    "$PHUX_BUILD_CHANNEL" "${PHUX_BUILD_SHA:?missing the $PHUX_BUILD_CHANNEL commit}"
fi
printf '%s rust=%s engine=blood\n' "$target" "$rust_cpu" \
  > "$receipt"
