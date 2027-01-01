#!/usr/bin/env bash
# Build distributable CLI binaries on phux's Blood engine (blood/engine/README.md), with an explicit
# Rust CPU floor. tools/src/dev/blood.ts sets the engine's, and packaging/check-engine-baseline.sh checks it.
# GHOSTTY_DIR names an engine already built, for a system whose clang is too old to build it.
# With phux-edge it builds only that (crates/phux-pairing), which has no engine in it.
set -euo pipefail
# shellcheck source=dev/lib/output.sh
source "$(dirname "${BASH_SOURCE[0]}")/../dev/lib/output.sh"

channel="${PHUX_BUILD_CHANNEL:-stable}"
target="${1:?usage: build-release-binaries.sh <target> [phux-edge]}"
program="${2:-phux}"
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
# Marks a distributed artifact (phux_config::instance::BuildKind::Release). A
# stamped server only hot-swaps into another stamped build, so a dev or
# local build copied over the installed binary can never replace it.
export PHUX_RELEASE_ARTIFACT=1
# next and blood ship commits. A numbered release takes the time for whole-program optimization. Without
# it a flood took the same processor time on both servers, and a typed key the same delay, within the noise.
# The edge always takes it: without, it has 44 MB instead of 33.8, and phux has room for 48 MiB.
[[ $channel == stable || $program == phux-edge ]] || export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
# The mold of Ubuntu 22.04 takes --strip-debug for --strip-all, and a crash report would name no function.
# So it strips nothing, and binutils takes the debug information out.
[[ $target != *-linux-gnu ]] || export CARGO_PROFILE_RELEASE_STRIP=none
compile() {
  cargo build --locked --release --bin "$1" "${@:2}"
  [[ $target == *-linux-gnu ]] || return 0
  [[ -z ${lines:-} ]] || objcopy --only-keep-debug --compress-debug-sections "target/release/$1" "$lines"
  strip --strip-debug "target/release/$1"
}
case "$program" in
  phux) ;;
  phux-edge)
    phux_info "release CPU baseline: target=$target rust=$rust_cpu program=phux-edge"
    # Lines for whoever reads a crash report, in a file beside it: nobody gets them with phux.
    lines=target/release/phux-edge.debug
    export CARGO_PROFILE_RELEASE_DEBUG=line-tables-only
    [[ $target != *-apple-darwin ]] || export CARGO_PROFILE_RELEASE_SPLIT_DEBUGINFO=packed
    # No default member of the workspace.
    compile phux-edge --package phux-pairing
    [[ $target != *-apple-darwin ]] || tar -cf "$lines" -C target/release phux-edge.dSYM
    bash "$(dirname "${BASH_SOURCE[0]}")/check-binary-portability.sh" target/release/phux-edge
    exit
    ;;
  *)
    phux_error "no release build of $program"
    exit 2
    ;;
esac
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
# phux attaches with the terminal client in blood/client, which phux carries inside its
# own executable: the archive's members, and so the installer and every updater, stay as they are.
# An engine built elsewhere brings it along.
PHUX_BLOOD_CLIENT="${PHUX_BLOOD_CLIENT:-$GHOSTTY_DIR/bin/bphux}"
if [[ ! -f $PHUX_BLOOD_CLIENT ]]; then
  PHUX_BLOOD_CLIENT="$PWD/target/blood/release/bphux"
  bun "$(dirname "${BASH_SOURCE[0]}")/../tools/main.ts" blood-client \
    "${XDG_CACHE_HOME:-$HOME/.cache}/phux/blood" "$PHUX_BLOOD_CLIENT"
fi
bash "$(dirname "${BASH_SOURCE[0]}")/check-binary-portability.sh" "$PHUX_BLOOD_CLIENT"
export PHUX_BLOOD_CLIENT
# The page of `phux web` rides along in the same way. An engine built elsewhere brings it too, and it is the same
# for every system. Xcode's clang makes no WebAssembly, so on a Mac it has to come from there.
PHUX_WEB_PAGE="${PHUX_WEB_PAGE:-$GHOSTTY_DIR/web}"
if [[ ! -f $PHUX_WEB_PAGE/phux.page ]]; then
  PHUX_WEB_PAGE="$PWD/target/blood/web"
  bun "$(dirname "${BASH_SOURCE[0]}")/../tools/main.ts" web-app build "$PHUX_WEB_PAGE"
fi
export PHUX_WEB_PAGE
phux_info "release CPU baseline: target=$target rust=$rust_cpu engine=$(basename "$GHOSTTY_DIR")"
receipt=target/release/.phux-cpu-baseline
rm -f -- "$receipt"
compile phux
# A numbered release goes by its version alone.
[[ $channel == stable ]] || bun "$(dirname "${BASH_SOURCE[0]}")/../tools/main.ts" build-name target/release/phux \
  "$channel" "${PHUX_BUILD_SHA:?missing the $channel commit}"
printf '%s rust=%s engine=blood\n' "$target" "$rust_cpu" \
  > "$receipt"
