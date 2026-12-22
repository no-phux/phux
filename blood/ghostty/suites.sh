#!/bin/sh
# Runs the suites that judge the engine, against whatever GHOSTTY_DIR names. Fails when a test
# fails that known-failures.txt does not list, or when a listed one passes.
#
# usage: suites.sh OUT [binding|phux ...]
# `phux` is every phux crate that drives a terminal. `binding` is the Rust binding crate's own
# suite; it needs BINDING_DIR, and is reported without being judged.
set -eu
out=$1
shift
engine=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$engine/../.." && pwd)
mkdir -p "$out"
for name in $(env | sed -n 's/^\(PHUX_[A-Z_]*\)=.*/\1/p'); do unset "$name"; done
export INSTA_UPDATE=no
plain() { sed 's/\x1b\[[0-9;]*m//g' "$out/$1.log"; }
run() {
    name=$1
    shift
    "$@" >"$out/$name.log" 2>&1 || true
    plain "$name" | grep -E '^ +(FAIL|SIG[A-Z]+|TIMEOUT|ABORT)' |
        sed -E 's/^ +[A-Z]+ \[[^]]*\] (\([^)]*\) )?//' | LC_ALL=C sort -u >"$out/$name.failed" || true
    # Without a summary nothing ran, which must not look like a pass.
    plain "$name" | grep -E '^ +Summary' || { tail -40 "$out/$name.log"; exit 1; }
}
bad=0
for suite in "${@:-phux}"; do
    case $suite in
    binding)
        cd "${BINDING_DIR:?set BINDING_DIR to a libghostty-rs checkout at the pinned revision}"
        run binding cargo nextest run --locked -p libghostty-vt --features vendored,png --no-fail-fast
        ;;
    phux)
        cd "$root"
        run phux cargo nextest run --no-fail-fast --features phux-vt/kitty \
            -p phux-vt -p phux-terminal -p phux-client-core -p phux-record -p phux-server-testkit
        LC_ALL=C sort -u "$engine/known-failures.txt" >"$out/known"
        new=$(LC_ALL=C comm -23 "$out/phux.failed" "$out/known")
        fixed=$(LC_ALL=C comm -13 "$out/phux.failed" "$out/known")
        [ -z "$new" ] || { bad=1; printf 'newly failing:\n%s\n' "$new"; }
        [ -z "$fixed" ] || { bad=1; printf 'now passing, so remove from known-failures.txt:\n%s\n' "$fixed"; }
        ;;
    esac
done
exit $bad
