#!/bin/sh
# A shell in a session of this server, with a command line from elsewhere: sh session.sh PHUXD PHUX. It wants a
# PHUX_PROFILE of its own, and finds the server where nobody said that it is.
set -eu
phuxd=$1 phux=$2
: "${PHUX_PROFILE:?}"
unset PHUX_SOCKET PHUX_TERMINAL_ID PHUX_TERMINAL_SERVER PHUX_CREATOR_SERVER
HOME=$(mktemp -d)
export HOME XDG_CONFIG_HOME="$HOME/c" XDG_DATA_HOME="$HOME/d" XDG_STATE_HOME="$HOME/s" XDG_CACHE_HOME="$HOME/k"
# Nobody reads what it says after the first line, which must not end it.
mkfifo "$HOME/said"
head -n 1 <"$HOME/said" &
"$phuxd" server 2>"$HOME/said" &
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
"$phux" send-keys one "'$phux' new --json -s two >'$HOME/two'" Enter
until_says '"evidence": "same_session"' cat "$HOME/two"
"$phux" send-keys one 'exit' Enter
until_says '^one  *0  *0' "$phux" ls
kill -TERM "$server"
trap - EXIT
wait "$server"
echo "ok: it ended by itself"
