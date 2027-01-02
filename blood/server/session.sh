#!/bin/sh
# A shell in a session of this server, with a command line from elsewhere: sh session.sh SERVER PHUX. It wants a
# PHUX_PROFILE of its own, and finds the server where nobody said that it is.
set -eu
server_program=$1 phux=$2
: "${PHUX_PROFILE:?}"
unset PHUX_SOCKET PHUX_TERMINAL_ID PHUX_TERMINAL_SERVER PHUX_CREATOR_SERVER
HOME=$(mktemp -d)
export HOME XDG_CONFIG_HOME="$HOME/c" XDG_DATA_HOME="$HOME/d" XDG_STATE_HOME="$HOME/s" XDG_CACHE_HOME="$HOME/k"
# A `gh` that does not come to an end, and says under which number it runs.
mkdir "$HOME/bin" "$HOME/repo"
printf '#!/bin/sh\necho $$ >"%s/gh"\nsleep 600\n' "$HOME" >"$HOME/bin/gh"
chmod +x "$HOME/bin/gh"
PATH="$HOME/bin:$PATH"
git init -q "$HOME/repo"
# Nobody reads what it says after the first line, which must not end it.
mkfifo "$HOME/said"
head -n 1 <"$HOME/said" &
"$server_program" server 2>"$HOME/said" &
server=$!
trap 'kill "$server" 2>/dev/null || true' EXIT

# Tries a command until what it prints has a word in it.
until_says() {
    word=$1 tries=0
    shift
    until "$@" >"$HOME/out" 2>&1 && grep -q "$word" "$HOME/out"; do
        tries=$((tries + 1))
        if [ "$tries" -ge 100 ]; then echo "no $word from: $*"; cat "$HOME/out"; exit 1; fi
        sleep 0.1
    done
    echo "ok: $word"
}
# Only once it is there: `new` would start a server of its own.
until_says '^0$' sh -c '"$1" ls >/dev/null 2>&1; echo $?' sh "$phux"
# A person started this: the system showed every process above it.
"$phux" new --json -s one >"$HOME/one"
until_says '"evidence": "issued"' cat "$HOME/one"
"$phux" send-keys one 'echo from-$((40+2))' Enter
until_says from-42 "$phux" snapshot one
# And this came from the program in that block.
"$phux" send-keys one "cd '$HOME/repo'; '$phux' new --json -s two >'$HOME/two'" Enter
until_says '"evidence": "same_session"' cat "$HOME/two"
"$phux" send-keys one 'exit' Enter
until_says '^one  *0  *0' "$phux" ls
# What the server runs for somebody ends with it, and before another program takes its place.
runs_gh() {
    rm -f "$HOME/gh"
    "$phux" git pr two >/dev/null 2>&1 &
    until_says '^[0-9]' cat "$HOME/gh"
}
runs_gh
# The program that shows a document goes along, with the same number.
echo 'A note' >"$HOME/note.md"
"$phux" show "$HOME/note.md" >/dev/null
shows() { ps -eo pid=,args= | awk -v program="$(dirname "$server_program")/phux" '$2 == program && $3 == "creator" && $4 == "document" { print $1 }'; }
shows=$(shows)
# Whoever waits for it may ask the next program for another.
had=$(cat "$HOME/gh")
"$phux" upgrade
if kill -0 "$had" 2>/dev/null; then
    echo "gh runs on after the upgrade"
    ps -eo pid,ppid,pgid,stat,args | grep "$had"
    exit 1
fi
if [ -z "$shows" ] || [ "$(shows)" != "$shows" ]; then echo "the document had $shows and has $(shows)"; exit 1; fi
echo "ok: the document goes along"
runs_gh
kill -TERM "$server"
trap - EXIT
wait "$server"
if kill -0 "$(cat "$HOME/gh")" 2>/dev/null; then echo "gh runs on after the end"; exit 1; fi
echo "ok: it ended by itself"
