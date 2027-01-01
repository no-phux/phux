// Fixture programs for setup.test.ts: a curl that serves, truncates or
// refuses to resume a download, and a Zig that checks the flags and caches
// build-vt-wasm.sh hands it.

/** curl: SETUP_TEST_CURL_MODE complete, resume (40 bytes then the rest) or no-range. */
export const CURL = `set -eu
resume=
output=
while [ "$#" -gt 0 ]; do
    case "$1" in
        -C) resume=$2; shift ;;
        -o) output=$2; shift ;;
    esac
    shift
done
[ -n "$output" ] || exit 1
case "\${SETUP_TEST_CURL_MODE:-complete}" in
    complete)
        echo complete >>"$SETUP_TEST_DOWNLOADS"
        cp "$SETUP_TEST_ARCHIVE" "$output" ;;
    resume|no-range)
        [ "$resume" = - ] || exit 1
        if [ ! -s "$output" ]; then
            echo partial >>"$SETUP_TEST_DOWNLOADS"
            head -c 40 "$SETUP_TEST_ARCHIVE" >"$output"
            exit 18
        fi
        if [ "$SETUP_TEST_CURL_MODE" = no-range ]; then
            echo refused-range >>"$SETUP_TEST_DOWNLOADS"
            exit 33
        fi
        echo resumed >>"$SETUP_TEST_DOWNLOADS"
        tail -c +41 "$SETUP_TEST_ARCHIVE" >>"$output" ;;
esac`;
