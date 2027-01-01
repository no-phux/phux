#!/bin/sh
# What has to hold before this server takes the place of the one in Rust: sh alone.sh PHUX. The one file, alone in a folder,
# on a PATH where nothing is, so that no other phux can answer for it, opens each kind of tile once. What waits for a part
# that is still to come is named and no failure, but `sh alone.sh --all PHUX` takes it for one.
# `--no-page` is for where there is no browser.
set -u
all=""
no_page=""
while :; do
    case $1 in
        --all) all=1 ;;
        --no-page) no_page=1 ;;
        *) break ;;
    esac
    shift
done
here=$(mktemp -d)
mkdir -p "$here/home/.config/phux" "$here/bin" "$here/nothing" "$here/run"
chmod 700 "$here/run"
printf '[defaults]\nshell = "/bin/sh"\n' >"$here/home/.config/phux/config.toml"
[ -z "${CHROME:-}" ] || printf 'browser = ["%s", "--no-sandbox"]\n' "$CHROME" >>"$here/home/.config/phux/config.toml"
cp "$1" "$here/bin/phux"
failed=0 waits=

# As on a computer that has nothing else of phux.
phux() {
    env -i PATH="$here/nothing" HOME="$here/home" SHELL=/bin/sh TERM=xterm-256color PHUX_PROFILE=alone \
        XDG_RUNTIME_DIR="$here/run" TMPDIR="$here" ${CHROME:+CHROME="$CHROME"} "$here/bin/phux" "$@"
}
until_true() {
    tries=0
    until "$@" >"$here/out" 2>&1; do
        tries=$((tries + 1))
        [ "$tries" -lt 100 ] || return 1
        sleep 0.1
    done
}
# tile WHAT WAITS-FOR COMMAND...: it opens, and runs on.
tile() {
    what=$1 for=$2
    shift 2
    if "$@" >"$here/out" 2>&1; then
        echo "ok: $what"
        if [ -n "$for" ]; then echo "   it waits for $for no more: take that out of alone.sh"; failed=1; fi
    elif [ -n "$for" ] && [ -z "$all" ]; then
        echo "waits for $for: $what"
        waits="$waits $what"
    else
        echo "NOT: $what"
        cat "$here/out"
        failed=1
    fi
}
terminal() {
    phux new --json -s one && phux send-keys one 'echo from-$((40+2))' Enter && until_true says from-42
}
says() { phux snapshot one | grep -q "$1"; }
document() { echo '# A note' >"$here/note.md" && phux show --session one "$here/note.md" && until_true shown 'A note'; }
# The text of any tile of the session.
shown() {
    for block in $(phux ls --json | tr -d ' "' | tr ',{}' '\n' | sed -n 's/^at://p'); do
        phux snapshot "$block" 2>/dev/null | grep -q "$1" && return 0
    done
    return 1
}
page() { phux show --session one http://127.0.0.1:9/; }
# Linux needs sway for it, which is no part of phux: then it says so.
window() {
    said=$(phux spawn --json --app /bin/sh -- -c 'sleep 60' 2>&1) && return
    case $said in *"needs sway"*) ;; *) echo "$said"; return 1 ;; esac
}

env -i PATH="$here/nothing" HOME="$here/home" SHELL=/bin/sh TERM=xterm-256color PHUX_PROFILE=alone \
    XDG_RUNTIME_DIR="$here/run" TMPDIR="$here" ${CHROME:+CHROME="$CHROME"} "$here/bin/phux" server 2>"$here/log" &
server=$!
trap 'kill "$server" 2>/dev/null; wait "$server" 2>/dev/null; rm -rf "$here"' EXIT
if until_true phux ls; then echo "ok: the server answers"; else echo "NOT: the server answers"; cat "$here/log"; exit 1; fi
if grep "nobody knows yet" "$here/log"; then echo "NOT: the edge is asked"; failed=1; fi
tile terminal "" terminal
tile document "" document
[ -n "$no_page" ] || tile page "" page
tile window "" window
if [ "$failed" != 0 ]; then echo "--- the log"; tail -n 20 "$here/log"; exit 1; fi
if [ -n "$waits" ]; then echo "the rest went well; still to come:$waits"; else echo "all went well"; fi
