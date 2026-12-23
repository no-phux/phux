#!/bin/sh
# Runs the suites that judge the engine, against whatever GHOSTTY_DIR names. Fails when a phux
# test fails.
#
# usage: suites.sh OUT [binding|history|phux ...]
# `phux` is the whole workspace, as `just test` builds it. `binding` is the Rust binding crate's own
# suite; it needs BINDING_DIR, and is reported without being judged. `history` is the part of `phux`
# that compares long sessions with libghostty; it takes seconds.
set -eu
out=$1
shift
root=$(cd "$(dirname "$0")/../.." && pwd)
mkdir -p "$out"
for name in $(env | sed -n 's/^\(PHUX_[A-Z_]*\)=.*/\1/p'); do unset "$name"; done
export INSTA_UPDATE=no
plain() { sed 's/\x1b\[[0-9;]*m//g' "$out/$1.log"; }
run() {
    name=$1
    shift
    code=0
    "$@" >"$out/$name.log" 2>&1 || code=$?
    plain "$name" | grep -E '^ +(FAIL|SIG[A-Z]+|TIMEOUT|ABORT)' |
        sed -E 's/^ +[A-Z]+ \[[^]]*\] (\([^)]*\) )?//' | LC_ALL=C sort -u >"$out/$name.failed" || true
    # Without a summary nothing ran, which must not look like a pass.
    plain "$name" | grep -E '^ +Summary' || { tail -40 "$out/$name.log"; exit 1; }
}
judge() { [ "$code" = 0 ] || { bad=1; printf 'failing:\n%s\n' "$(cat "$out/$1.failed")"; }; }
bad=0
for suite in "${@:-phux}"; do
    case $suite in
    binding)
        cd "${BINDING_DIR:?set BINDING_DIR to a libghostty-rs checkout at the pinned revision}"
        run binding cargo nextest run --locked -p libghostty-vt --features vendored,png --no-fail-fast
        ;;
    history)
        cd "$root"
        run history cargo nextest run --locked --no-fail-fast -p phux-vt --all-features --test history --test prompt_resize
        judge history
        ;;
    phux)
        cd "$root"
        # shellcheck disable=SC2046 # the list of features is words
        run phux cargo nextest run --locked --no-fail-fast --workspace $(just --evaluate TEST_FEATURES)
        judge phux
        ;;
    esac
done
exit $bad
