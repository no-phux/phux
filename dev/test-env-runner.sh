#!/usr/bin/env bash
# Cargo target runner: strip inherited phux state from every test process.
#
# A shell inside a production phux pane exports PHUX_SOCKET, PHUX_TERMINAL_ID,
# and sometimes PHUX_WS_TOKENS and the TLS paths. Those reach anything Cargo
# starts, so a bare `cargo nextest run` or `cargo test` in that pane would
# otherwise aim its tests at the live server. `.cargo/config.toml` installs
# this script as the runner for all Unix targets, which is the one hook that
# covers both test drivers and that can remove a variable, not just set it.
# Nextest setup scripts cannot unset, and per-suite helpers cover one suite.
#
# Removal is the default: a new variable is scrubbed without anyone listing it.
# keep_phux_var names the test knobs, none of which addresses a server. They
# are read by tests, recipes set them, and a pane does not export them.
#
# Cargo also uses a target runner for `cargo run`, which is left alone: dev
# recipes set PHUX_* on purpose there, and the dev/production guards in
# phux-config-core cover it. Test binaries are the only executables Cargo
# places directly in a `deps` directory or, from Cargo 1.100, in a
# `build/<package>/<hash>/out` directory; `cargo run` gets the uplifted copy.
#
# PHUX_SCRUB_CANARY is planted by `.cargo/config.toml` [env]. Its absence in
# crates/phux-config-core/tests/test_env_runner.rs proves this runner ran.
#
# `--all` scrubs for whatever command follows, for test entrypoints that do
# not go through Cargo (just recipes running example scripts).

keep_phux_var() {
    case "$1" in
        PHUX_AUTO_SPAWN_EXIT_AFTER_IDLE | PHUX_NO_UPDATE_CHECK) return 0 ;;
        PHUX_TEST_* | PHUX_CAPTURE_* | PHUX_UPDATE_* | PHUX_PERF_* | PHUX_E2E_*) return 0 ;;
        PHUX_BLESS_FROZEN) return 0 ;;
        PHUX_DECODE_FUZZ_* | PHUX_GLASS_PREVIEW_* | PHUX_PIXELS_DUMP) return 0 ;;
        PHUX_GALLERY_OWNER | PHUX_LIVE_PATH_TABLE_ONLY | PHUX_TRACE_DIR | PHUX_WSL_DISTRO) return 0 ;;
        PHUX_DESKTOP_DEV_SOCKET) return 1 ;;
        PHUX_DESKTOP_*) return 0 ;;
    esac
    return 1
}

# Only the occasional janitor needs Python (already used by the test tools).
# Close Cargo's jobserver and any caller locks/pipes before the expensive walk.
# Keep a single lock inode across scans: find inherits it through exec, so a
# slow scan cannot overlap its successor and an interrupted scan unlocks too.
prune_state() {
    exec python3 -I -S -c '
import fcntl, os, stat, sys, time

os.closerange(3, os.sysconf("SC_OPEN_MAX"))
root = sys.argv[1]
flags = os.O_CREAT | os.O_WRONLY | os.O_NOFOLLOW | os.O_NONBLOCK
fd = os.open(os.path.join(root, ".prune"), flags, 0o600)
try:
    fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
except BlockingIOError:
    sys.exit(0)
stamp = os.fstat(fd)
if not stat.S_ISREG(stamp.st_mode) or stamp.st_nlink != 1:
    sys.exit(0)
if stamp.st_size and 0 <= time.time() - stamp.st_mtime < 3600:
    sys.exit(0)
os.write(fd, b"1")
os.set_inheritable(fd, True)
os.execlp("find", "find", root, "-mindepth", "1", "-maxdepth", "1",
          "!", "-name", ".prune", "-mmin", "+1440", "-exec", "rm", "-rf", "{}", "+")
' "$1"
}

scrub=
if [[ "${1:-}" == --all ]]; then
    shift
    scrub=1
else
    dir="${1%/*}"
    [[ "${dir##*/}" == deps ]] && scrub=1
    # Cargo 1.100's build-dir layout: build/<package>/<hash>/out/<test>-<hash>.
    [[ "$dir" =~ /build/[^/]+/[^/]+/out$ ]] && scrub=1
    unset dir
fi

# macOS strips DYLD_* on the way through the system `env` and `sh`. Nextest
# saves copies for exactly this case; put them back.
for name in "${!NEXTEST_DYLD_@}" "${!NEXTEST_LD_@}"; do
    export "${name#NEXTEST_}=${!name}"
done
unset name

if [[ -n "$scrub" ]]; then
    # `switch-judge`: the Rust phux has a name of its own, for the tests about it.
    # No variable that a program might look at leads to it.
    if [[ -n "${PHUX_TEST_NO_RUST:-}" ]]; then
        export PHUX_TEST_RUST="${NEXTEST_BIN_EXE_phux:-${CARGO_BIN_EXE_phux:-}}"
        unset NEXTEST_BIN_EXE_phux CARGO_BIN_EXE_phux
    fi
    for name in "${!PHUX_@}"; do
        keep_phux_var "$name" || unset "$name"
    done
    unset name
    # Each test process gets its own state directory. The developer's real
    # $XDG_STATE_HOME holds the dev profile's plugin invocation store, whose
    # admission bound and root lock tests otherwise share, fill and contend
    # for. A test that needs a specific one still sets its own. Directories
    # left by earlier runs are pruned after a day, now and then.
    state_root="${TMPDIR:-/tmp}/phux-test-state"
    mkdir -p "$state_root" || exit 1
    if ((RANDOM % 64 == 0)); then
        prune_state "$state_root" </dev/null >/dev/null 2>&1 &
    fi
    XDG_STATE_HOME="$(mktemp -d "$state_root/XXXXXX")" || exit 1
    export XDG_STATE_HOME
    unset state_root
fi
unset scrub

exec "$@"
