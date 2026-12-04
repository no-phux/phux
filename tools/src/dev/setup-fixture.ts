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

/** The installed Zig for build-vt-wasm.sh: each build emits the next line of SETUP_TEST_BUILDS. */
export const FIXTURE_ZIG = (version: string): string => `#!/bin/sh
if [ "$1" = version ]; then echo '${version}'; exit; fi
test -n "$ZIG_GLOBAL_CACHE_DIR" || exit 1
option() {
  key="$1"
  shift
  while [ "$#" -gt 1 ]; do
    if [ "$1" = "$key" ]; then printf '%s' "$2"; return; fi
    shift
  done
  return 1
}
case " $* " in
  *' --fetch=needed '*)
    echo fetch >>"$SETUP_TEST_ZIG_CALLS"
    if [ -n "\${SETUP_TEST_FETCH_FAIL:-}" ]; then echo 'fixture mirror rejected'; exit 23; fi
    grep -Fq 'https://deps.files.ghostty.org/aro-d0c8c4d9c55daa7ef6e40cf0f630a5b5e900989b.tar.gz' build.zig.zon || exit 1
    grep -Fq "$SETUP_TEST_ARO" build.zig.zon || exit 1
    package="$(option --pkg-dir "$@")" || exit 1
    cache="$(option --cache-dir "$@")" || exit 1
    test "$package" = "$SETUP_TEST_EXPECT_SOURCE/zig-pkg" || { echo 'wrong mirror package directory'; exit 1; }
    test "$ZIG_GLOBAL_CACHE_DIR" = "$(dirname "$cache")/zig-mirror-global" || exit 1
    mkdir -p "$package/$SETUP_TEST_ARO"
    exit 0 ;;
esac
echo compile >>"$SETUP_TEST_ZIG_CALLS"
test "$PWD" = "$SETUP_TEST_EXPECT_SOURCE" || exit 1
test -d "zig-pkg/$SETUP_TEST_ARO" || { echo 'mirror not materialized before compile'; exit 1; }
test ! -e "$ZIG_GLOBAL_CACHE_DIR/compiled" || { echo 'compiler cache was reused'; exit 1; }
case "$ZIG_GLOBAL_CACHE_DIR" in
  */zig-global-1) mkdir -p "$ZIG_GLOBAL_CACHE_DIR/p"; printf fetched >"$ZIG_GLOBAL_CACHE_DIR/p/package" ;;
  */zig-global-[23]) test -f "$ZIG_GLOBAL_CACHE_DIR/p/package" || { echo 'fetched package cache was lost'; exit 1; } ;;
  *) echo 'compile did not use an independent cache'; exit 1 ;;
esac
printf compiled >"$ZIG_GLOBAL_CACHE_DIR/compiled"
case " $* " in *' -Doptimize=safe '*) ;; *) exit 1 ;; esac
case " $* " in *' --seed=0 '*) ;; *) exit 1 ;; esac
case " $* " in *' -j1 '*) ;; *) exit 1 ;; esac
case " $* " in *' --global-cache-dir '*|*' --seed '*) exit 1 ;; esac
bytes=rebuilt
if [ -s "$SETUP_TEST_BUILDS" ]; then
  bytes="$(head -n 1 "$SETUP_TEST_BUILDS")"
  sed 1d "$SETUP_TEST_BUILDS" >"$SETUP_TEST_BUILDS.next"
  mv "$SETUP_TEST_BUILDS.next" "$SETUP_TEST_BUILDS"
fi
while [ "$#" -gt 0 ]; do
  if [ "$1" = --prefix ]; then
    mkdir -p "$2/bin"
    printf '%s' "$bytes" >"$2/bin/ghostty-vt.wasm"
    exit
  fi
  shift
done
exit 1
`;
