#!/bin/sh
# Runs the suites that judge the engine, against whatever GHOSTTY_DIR names, and prints pass counts.
#
# usage: suites.sh OUT [binding|phux ...]
# `binding` is the Rust binding crate's own suite; `phux` is every phux crate that drives a terminal.
set -eu
out=$1
shift
here=$(cd "$(dirname "$0")/../.." && pwd)
mkdir -p "$out"
for name in $(env | sed -n 's/^\(PHUX_[A-Z_]*\)=.*/\1/p'); do unset "$name"; done
run() {
    name=$1
    shift
    rc=0
    "$@" >"$out/$name.log" 2>&1 || rc=$?
    sed 's/\x1b\[[0-9;]*m//g' "$out/$name.log" | grep -E '^ +(FAIL|SIG[A-Z]+|TIMEOUT|ABORT)' |
        sed -E 's/^ +([A-Z]+) \[[^]]*\] (\([^)]*\) )?/\1 /' | sort -u >"$out/$name.failed" || true
    echo "$name: $(sed "s/\x1b\[[0-9;]*m//g" "$out/$name.log" | grep -E "^ +Summary|^error(\[|: could)" | head -1) (exit $rc)"
}
for suite in "${@:-phux}"; do
    case $suite in
    binding)
        cd "${BINDING_DIR:?set BINDING_DIR to a libghostty-rs checkout at the pinned revision}"
        CARGO_TARGET_DIR="$here/target/blood-binding" run binding \
            cargo gc nextest run --locked -p libghostty-vt --features vendored,png --no-fail-fast
        ;;
    phux)
        cd "$here"
        run phux cargo gc nextest run --no-fail-fast --features phux-vt/kitty \
            -p phux-vt -p phux-terminal -p phux-client-core -p phux-record -p phux-server-testkit
        ;;
    esac
done
