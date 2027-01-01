#!/bin/sh
# Who counts as the person, with a server that the system runs as a service: service.sh PHUX
# On a Mac launchd runs it, elsewhere this shell. Everything is under a name of its own and goes at the end.
set -u
here="$(mktemp -d /tmp/psv.XXXXXX)"
phux=$1
label="sh.phux.try.$$"
export HOME="$here" XDG_CONFIG_HOME="$here/c" XDG_STATE_HOME="$here/s" XDG_DATA_HOME="$here/d" XDG_CACHE_HOME="$here/k" XDG_RUNTIME_DIR="$here/r"
export PHUX_PROFILE=service-try PHUX_SOCKET="$here/r/try.sock" SHELL=/bin/sh PHUX_NO_UPDATE_CHECK=1
mkdir -p "$here/c/phux-service-try" "$here/c/phux" "$here/web" && mkdir -m 700 "$here/r"
server=
failed=0
ends() {
    if [ -n "$server" ]; then kill "$server"; wait "$server"; fi 2>/dev/null
    [ "$(uname)" != Darwin ] || launchctl bootout "gui/$(id -u)/$label" 2>/dev/null || launchctl bootout "user/$(id -u)/$label" 2>/dev/null
    rm -rf "$here"
}
trap ends EXIT
cat >"$here/web/phux-plugin.toml" <<'T'
id = "acme.web"
name = "Web"
version = "0.1.0"
min_phux_version = "0.1.0"
[[creators]]
name = "acme.web"
command = ["./run"]
opens = [{ flavor = "site", schemes = ["https"] }]
T
printf '#!/bin/sh\n"%s" relaunch "$(cat "%s/block")" >"%s/creator" 2>&1\n' "$phux" "$here" "$here" >"$here/web/run"
chmod +x "$here/web/run"
for dir in phux phux-service-try; do
    printf '[defaults]\nshell = "/bin/sh"\n[[plugins]]\nmanifest = "%s/web/phux-plugin.toml"\nenabled = true\n' "$here" >"$here/c/$dir/config.toml"
done
if [ "$(uname)" = Darwin ]; then
    {
        echo '<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>Label</key><string>'"$label"'</string>'
        echo '<key>ProgramArguments</key><array><string>'"$phux"'</string><string>server</string></array><key>RunAtLoad</key><true/>'
        echo '<key>StandardErrorPath</key><string>'"$here/log"'</string><key>EnvironmentVariables</key><dict>'
        for name in HOME XDG_CONFIG_HOME XDG_STATE_HOME XDG_DATA_HOME XDG_CACHE_HOME XDG_RUNTIME_DIR PHUX_PROFILE PHUX_SOCKET SHELL PHUX_NO_UPDATE_CHECK PATH; do
            eval "value=\$$name"
            echo "<key>$name</key><string>$value</string>"
        done
        echo '</dict></dict></plist>'
    } >"$here/it.plist"
    plutil -lint "$here/it.plist"
    launchctl bootstrap "gui/$(id -u)" "$here/it.plist" || launchctl bootstrap "user/$(id -u)" "$here/it.plist"
else
    "$phux" server 2>"$here/log" &
    server=$!
fi
for _ in $(seq 100); do "$phux" ls >/dev/null 2>&1 && break; sleep 0.1; done
"$phux" --version
[ "$(uname)" != Darwin ] || ps -axo pid=,ppid=,args= | awk -v s="$phux" '$3 == s && $4 == "server"' | while read -r pid up rest; do
    echo "the server: $pid below $up, session $(python3 -I -c 'import os, sys; print(os.getsid(int(sys.argv[1])))' "$pid")"
done
"$phux" new -s one --json >/dev/null
"$phux" spawn --retain 600 -- sh -c 'exit 3' >"$here/block" || failed=1
sleep 1
is() {
    what=$1
    word=$2
    for _ in $(seq 100); do [ -s "$3" ] && break; sleep 0.1; done
    if grep -q "$word" "$3"; then echo "ok: $what"; else echo "NOT: $what"; failed=1; fi
    sed 's/^/    /' "$3"
}
block="$(cat "$here/block")"
"$phux" relaunch "$block" >"$here/person" 2>&1
is "a terminal beside it is the person" "approve it at a terminal" "$here/person"
cat >"$here/leaves.sh" <<T
perl -e 'use POSIX; exit if fork; POSIX::setsid(); exit if fork; sleep 1; exec "/bin/sh", "-c", q("$phux" relaunch $block >"$here/left" 2>&1)'
T
"$phux" send-keys one "sh $here/leaves.sh" Enter >/dev/null
is "a program that left its pane is not" "and not a program that was started in a block" "$here/left"
"$phux" send-keys one "'$phux' relaunch $block >'$here/inside' 2>&1" Enter >/dev/null
is "nor is one in its pane" "and not a program that was started in a block" "$here/inside"
"$phux" spawn --app chrome --browser https://a.invalid >/dev/null 2>&1 || true
"$phux" show https://a.invalid >"$here/show" 2>&1 || true
is "nor is the program of a creator" "and not a program that was started in a block" "$here/creator"
[ "$failed" = 0 ] || { echo "--- log"; tail -20 "$here/log"; cat "$here/show"; }
exit "$failed"
