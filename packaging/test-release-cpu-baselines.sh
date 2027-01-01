#!/usr/bin/env bash
# Fail when the release builder stops selecting its portable CPU floor. The
# static half (which surfaces call it) is tools/src/policy/release-cpu-baselines.test.ts.
set -euo pipefail
# shellcheck source=dev/lib/output.sh
source "$(dirname "${BASH_SOURCE[0]}")/../dev/lib/output.sh"

ROOT="$(CDPATH='' cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

# Run the real builder against a fake cargo in a scratch directory, so the
# receipt it writes never lands in this checkout's target/.
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
mkdir "$tmp/bin" "$tmp/work"
cat > "$tmp/bin/cargo" <<'EOF'
#!/usr/bin/env bash
mkdir -p target/release
printf '%s\n%s\n%s\nlto %s\n' "$RUSTFLAGS" "$GHOSTTY_DIR" "$*" "${CARGO_PROFILE_RELEASE_LTO:-whole}"
EOF
printf '#!/bin/sh\necho "strip $CARGO_PROFILE_RELEASE_STRIP $*"\n' > "$tmp/bin/strip"
printf '#!/bin/sh\necho "objcopy $CARGO_PROFILE_RELEASE_DEBUG $*"\n' > "$tmp/bin/objcopy"
# Says what the build is called with.
printf '#!/bin/sh\nshift; echo "bun $*"\n' > "$tmp/bin/bun"
chmod +x "$tmp/bin/cargo" "$tmp/bin/strip" "$tmp/bin/objcopy" "$tmp/bin/bun"
# As the blood channel builds, with a terminal client that needs nothing.
GIT_DIR="$(git rev-parse --absolute-git-dir)"
export GIT_DIR PHUX_BUILD_CHANNEL=blood PHUX_BUILD_SHA=HEAD
mkdir -p "$tmp/engine/bin"
touch "$tmp/engine/bin/bphux"
printf '#!/bin/sh\n' > "$tmp/bin/readelf"
chmod +x "$tmp/bin/readelf"
build() { (cd "$tmp/work" && GHOSTTY_DIR="$tmp/engine" PATH="$tmp/bin:$PATH" bash "$ROOT/packaging/build-release-binaries.sh" "$@"); }
# The archive that a Mac's build checks, and what it is asked with: $MINOS is the macOS it says.
mkdir -p "$tmp/engine/lib"
touch "$tmp/engine/lib/libghostty-vt.a"
# shellcheck disable=SC2016 # expands when the fake runs
printf '#!/bin/sh\nfor minos in ${MINOS:-14.4}; do echo " minos $minos"; done\n' > "$tmp/bin/otool"
chmod +x "$tmp/bin/otool"
check_target() {
  output="$(build "$1")"
  grep -Fxq -- "$2" <<<"$output"
  grep -Fxq -- "$tmp/engine" <<<"$output"
  grep -Fq -- 'build --locked --release --bin phux' <<<"$output"
  grep -Fxq 'bun build-name target/release/phux blood HEAD' <<<"$output"
  grep -Fxq -- "$1 rust=$3 engine=blood" "$tmp/work/target/release/.phux-cpu-baseline"
}
check_target x86_64-unknown-linux-gnu '-C target-cpu=x86-64 -C link-arg=-fuse-ld=mold' x86-64
check_target aarch64-unknown-linux-gnu '-C target-cpu=generic -C link-arg=-fuse-ld=mold' generic
# The names of functions stay in a Linux program.
grep -Fxq 'strip none --strip-debug target/release/phux' <<<"$output"
if grep -q '^objcopy ' <<<"$output"; then
  phux_error 'the lines of phux are kept, which nobody asked for'
  exit 1
fi
# The edge is built for the same processors, without an engine, and stripped as phux is. It is always optimized whole.
touch "$tmp/work/target/release/phux-edge"
# Its lines are taken out before they are stripped.
lines_kept='objcopy line-tables-only --only-keep-debug --compress-debug-sections target/release/phux-edge target/release/phux-edge.debug
strip none --strip-debug target/release/phux-edge'
edge="$(GHOSTTY_DIR='' build x86_64-unknown-linux-gnu phux-edge)"
if ! grep -Fxq -- '-C target-cpu=x86-64 -C link-arg=-fuse-ld=mold' <<<"$edge" ||
  ! grep -Fxq 'build --locked --release --bin phux-edge --package phux-pairing' <<<"$edge" ||
  [[ $(grep -E '^(objcopy|strip) ' <<<"$edge") != "$lines_kept" ]] ||
  ! grep -Fxq 'lto whole' <<<"$edge" || ! grep -Fxq 'lto off' <<<"$output" || grep -q '^bun ' <<<"$edge" || build x86_64-unknown-linux-gnu phux-other >/dev/null 2>&1; then
  phux_error 'the edge is not built as phux is'
  exit 1
fi
# The archive is checked as on a Mac.
printf '#!/bin/sh\necho Darwin\n' > "$tmp/bin/uname"
chmod +x "$tmp/bin/uname"
check_target aarch64-apple-darwin '-C target-cpu=apple-m1' apple-m1
# A Mac's program says 14.4, no less and no more, and no part of the engine's archive says more.
touch "$tmp/program"
portable() { MINOS="$1" PATH="$tmp/bin:$PATH" bash "$ROOT/packaging/check-binary-portability.sh" "${@:2}" >/dev/null 2>&1; }
if ! portable 14.4 "$tmp/program" || ! portable '11.0 14.4' "$tmp/engine/lib/libghostty-vt.a" ||
  portable 11.0 "$tmp/program" || portable 15.0 "$tmp/program" ||
  portable '14.4 15.0' "$tmp/engine/lib/libghostty-vt.a"; then
  phux_error 'the macOS floor is not held'
  exit 1
fi
# The rest is as on Linux, wherever this runs.
printf '#!/bin/sh\necho Linux\n' > "$tmp/bin/uname"

# A numbered release goes by its version alone, and next by its commit as blood does.
if grep -Fq build-name <<<"$(PHUX_BUILD_CHANNEL=stable PHUX_BUILD_SHA='' build x86_64-unknown-linux-gnu)" ||
  ! grep -Fxq 'bun build-name target/release/phux next HEAD' <<<"$(PHUX_BUILD_CHANNEL=next build x86_64-unknown-linux-gnu)"; then
  phux_error 'a build has the wrong name for its channel'
  exit 1
fi
if build x86_64-apple-darwin >/dev/null 2>&1; then
  phux_error 'release CPU baseline drift: unsupported target was accepted'
  exit 1
fi
# An engine that cannot be built ends the release; it never falls back to libghostty.
printf '#!/bin/sh\nexit 1\n' > "$tmp/bin/bun"
if (cd "$tmp/work" && env -u GHOSTTY_DIR PATH="$tmp/bin:$PATH" \
  bash "$ROOT/packaging/build-release-binaries.sh" aarch64-apple-darwin) >/dev/null 2>&1; then
  phux_error 'release engine: a failed engine build was ignored'
  exit 1
fi

phux_ok 'release CPU baseline contracts passed'
