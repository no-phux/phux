#!/bin/sh
# What only a Mac can show of this server: sh on_a_mac.sh PHUXD PHUX. It wants a PHUX_PROFILE of its own. Each check says
# how it went, and the last line whether all went well. Elsewhere it does those that are the same there.
set -u
umask 022
here=$(mktemp -d)
echo "in $here"
: "${PHUX_PROFILE:?}"
cp "$1" "$here/phuxd"
cp "$2" "$here/phux"
phuxd=$here/phuxd phux=$here/phux
unset PHUX_SOCKET PHUX_TERMINAL_ID PHUX_TERMINAL_SERVER PHUX_CREATOR_SERVER
HOME=$here/home
export HOME XDG_CONFIG_HOME="$HOME/c" XDG_DATA_HOME="$HOME/d" XDG_STATE_HOME="$HOME/s" XDG_CACHE_HOME="$HOME/k" SHELL=/bin/sh
mkdir -p "$HOME/c/phux" "$here/elsewhere"
cd "$here" || exit 1
mac=$(uname | grep -c Darwin)
failed=0
server=

said() {
    if [ "$1" = 0 ]; then echo "ok: $2"; else echo "NOT: $2"; failed=1; fi
}
# Tries for ten seconds.
until_true() {
    tries=0
    until "$@" >"$here/out" 2>&1; do
        tries=$((tries + 1))
        [ "$tries" -lt 100 ] || return 1
        sleep 0.1
    done
}
check() {
    what=$1
    shift
    until_true "$@"
    done=$?
    said "$done" "$what"
    [ "$done" = 0 ] || cat "$here/out"
}
has() { word=$1; shift; "$@" 2>&1 | grep -q -- "$word"; }
none() { ! "$@"; }
answers() { "$phux" ls; }
starts() {
    "$phuxd" server 2>>"$here/log" &
    server=$!
    check "the server answers" answers
}
ends() {
    kill -TERM "$server"
    wait "$server"
    server=
}
trap '[ -z "$server" ] || kill "$server" 2>/dev/null' EXIT

awake() { ps -axo args= | grep -c "^caffeinate -i -w $server\$"; }
one_awake() { [ "$(awake)" = 1 ]; }
printf '[defaults]\nshell = "/bin/sh"\n' >"$HOME/c/phux/config.toml"
if [ "$mac" = 1 ]; then echo 'keep-awake = "always"' >>"$HOME/c/phux/config.toml"; fi
starts
"$phux" new --json -s one >/dev/null
if [ "$mac" = 1 ]; then check "the Mac is kept awake" one_awake; fi

# The shell of this does not say where it is.
"$phux" send-keys one "cd '$here/elsewhere'" Enter
check "the folder of a shell that does not say it" has '"directory": ".*elsewhere"' "$phux" resource show one --json
"$phux" send-keys one "sleep 654 &" Enter
sleep_of() { ps -axo pid=,args= | awk '$2 == "sleep" && $3 == "654" { print $1 }'; }
runs_sleep() { [ -n "$(sleep_of)" ]; }
check "something runs in the background" runs_sleep
behind=$(sleep_of)

# The server goes on with what runs, and a program that is no server takes nothing from it.
"$phux" upgrade >"$here/up" 2>&1
said $? "an upgrade"
[ "$(sleep_of)" = "$behind" ]
said $? "what ran in the background goes on"
if [ "$mac" = 1 ]; then check "it is kept awake by one program, not two" one_awake; fi
mv "$phuxd" "$here/good"
cp /usr/bin/false "$phuxd"
none "$phux" upgrade >"$here/up" 2>&1
said $? "an upgrade to what is no server is refused"
cat "$here/up"
check "the server goes on after it" answers
[ "$(sleep_of)" = "$behind" ]
said $? "and what runs in it"
mv -f "$here/good" "$phuxd"
# New at its place: a Mac may end it at its first start.
cp "$phuxd" "$here/next" && mv -f "$here/next" "$phuxd"
"$phux" upgrade >"$here/up" 2>&1
said $? "an upgrade to a program that is new at its place"

# What a program copies goes to who looks at it.
attach() {
    # A new terminal has no size on a Mac.
    if [ "$mac" = 1 ]; then TERM=xterm-256color script -q -F "$here/seen" /bin/sh -c "stty rows 24 cols 80; exec '$phux' attach one"; else script -qfc "'$phux' attach one" "$here/seen"; fi
}
mkfifo "$here/keys"
# A Mac counts a named pipe as a socket, which `script` does not take.
cat "$here/keys" | attach >/dev/null 2>"$here/attach" &
exec 3>"$here/keys"
sleep 2
"$phux" send-keys one "printf from-pane | '$phux' clipboard copy" Enter
if grep -q "without its terminal UI" "$here/seen"; then echo "not tried: what a program copies, as this phux can't attach"; else check "what a program copies comes to who is attached" grep -q "52;c;$(printf from-pane | base64)" "$here/seen"; fi
echo "it got $(wc -c <"$here/seen") bytes"; cat "$here/attach"; tail -c 2000 "$here/seen" | cat -v | tail -20; "$phux" snapshot one 2>&1 | head -12
exec 3>&-
kill "$behind" 2>/dev/null
was=$server
ends
if [ "$mac" = 1 ]; then
    server=$was
    check "the Mac may sleep once the server has ended" none one_awake
    server=
    # The unit of this profile, as launchd runs it.
    label=com.phux.server.$PHUX_PROFILE
    job=gui/$(id -u)/$label
    plist=$HOME/Library/LaunchAgents/$label.plist
    mkdir -p "$(dirname "$plist")"
    /usr/libexec/PlistBuddy -c "Add :Label string $label" -c "Add :RunAtLoad bool true" -c "Add :ProgramArguments array" \
        -c "Add :ProgramArguments:0 string $phuxd" -c "Add :ProgramArguments:1 string server" -c "Add :EnvironmentVariables dict" \
        "$plist" >/dev/null
    for name in HOME PHUX_PROFILE XDG_CONFIG_HOME XDG_DATA_HOME XDG_STATE_HOME XDG_CACHE_HOME SHELL; do
        /usr/libexec/PlistBuddy -c "Add :EnvironmentVariables:$name string $(printenv "$name")" "$plist"
    done
    launchctl bootstrap "gui/$(id -u)" "$plist"
    said $? "launchd takes the unit"
    check "its server answers" answers
    pid_of() { launchctl print "$job" | awk '$1 == "pid" { print $3; exit }'; }
    before=$(pid_of)
    "$phux" upgrade
    said $? "an upgrade under launchd"
    [ -n "$before" ] && [ "$(pid_of)" = "$before" ]
    said $? "launchd still has the same process ($before)"
    has "state = running" launchctl print "$job"
    said $? "and says that it runs"
    launchctl bootout "$job"
fi
if [ "$failed" = 0 ]; then echo "all went well"; else echo "--- the log"; tail -n 40 "$here/log"; exit 1; fi
