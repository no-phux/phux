#!/usr/bin/env bash
# What a person with a Mac does: OLD from the install script, a server with a pane and an attached window, and then
# `phux update` to NEW. With `service` the server is the one of launchd, in the home of this user.
set -uo pipefail
old=$1 new=$2 how=$3 red=0
work="$(cd "$(mktemp -d /tmp/mu.XXXXXX)" && pwd -P)"
for name in $(env | sed -nE 's/^((PHUX|XDG)_[A-Z0-9_]*)=.*/\1/p'); do unset "$name"; done
export SHELL=/bin/sh PHUX_NO_AUTO_LISTEN=1
if [ "$how" = plain ]; then export HOME="$work/home"; mkdir -p "$HOME"; fi
mkdir -p "$HOME/.config/phux"
printf '[defaults]\nshell = "/bin/sh"\n' >"$HOME/.config/phux/config.toml"
bin="$HOME/.local/bin"
phux() { "$bin/phux" "$@"; }
ok() { echo "ok    $*"; }
bad() { echo "RED   $*"; red=1; }
is() { if [ "$2" = "$3" ]; then ok "$1: $3"; else bad "$1: $3, and it should be $2"; fi; }
said() { phux status --json | jq -r "$1"; }
# The file that the process runs, and not what its name says.
runs() { PATH="$PATH:/usr/sbin" lsof -a -p "$1" -d txt -Fn 2>/dev/null | sed -n 's/^n//p' | head -1; }

curl -fsSL https://phux.sh/install -o "$work/install.sh"
sh "$work/install.sh" --version "$old" --no-modify-path --install-dir "$bin" || exit 1
is "installed" "phux $old" "$(phux --version)"
if [ "$how" = service ]; then phux service install || bad "no service"; sleep 3; phux service status; fi
phux new --json -s work -- /bin/sh >/dev/null || exit 1
phux send-keys work 'x=kept; echo "$$" >"$HOME/shell.pid"; echo $x-$((40+2))' Enter
cat >"$work/window.exp" <<X
set timeout -1
set stty_init "rows 30 cols 100"
log_user 0
log_file -noappend "$work/screen"
spawn -noecho "$bin/phux" attach work
expect eof
X
TERM=xterm-256color expect "$work/window.exp" >"$work/window.says" 2>&1 </dev/null &
window=$!
for _ in $(seq 20); do grep -q kept-42 "$work/screen" 2>/dev/null && break; sleep 1; done
grep -q kept-42 "$work/screen" && ok "a window is attached and shows the pane" || bad "the window does not show the pane"
attached() { phux status --json | jq -r "[.. | .clients? // empty | numbers] | add // 0"; }
is "windows attached" 1 "$(attached)"
server=$(said .pid) shell=$(cat "$HOME/shell.pid")
is "version of the server before" "$old" "$(said '.version // .server_version // .server.version')"
echo "--    server $server, ps: $(ps -o command= -p "$server")"
echo "--    its file: $(runs "$server")"
case "$(runs "$server")" in *"/Versions/"*"$old"*"/phux Server.app/"*) ok "it runs from the Server.app of $old" ;; *) bad "it does not run from the Server.app of $old" ;; esac

echo "== phux update"
phux update; echo "--    it ended with $?"
sleep 4
after=$(said .pid)
echo "== after it"
is "version on disk" "phux $new" "$(phux --version)"
is "1. version of the server" "$new" "$(said '.version // .server_version // .server.version')"
echo "--    server $after, ps: $(ps -o command= -p "$after")"
echo "--    its file: $(runs "$after")"
ps -axo pid,command | grep '[p]hux Server.app'
case "$(runs "$after")" in *"/Versions/"*"$new"*"/phux Server.app/"*) ok "2. it runs from the Server.app of $new" ;; *) bad "2. it does not run from the Server.app of $new" ;; esac
phux send-keys work 'echo $x-$((40+3))-$$' Enter
for _ in $(seq 20); do phux snapshot work | grep -q "kept-43-$shell" && break; sleep 1; done
phux snapshot work | grep "^kept-"
phux snapshot work | grep -q "^kept-43-$shell" && ok "3. the variable and the shell $shell are there" || bad "3. the variable or the shell $shell is gone"
is "server process" "$server" "$after"
kill -0 "$window" 2>/dev/null && grep -q "kept-43" "$work/screen" && ok "the window is still there and shows what is new" || bad "the window is gone or stands still"
is "windows attached after it" 1 "$(attached)"
if [ "$how" = service ]; then
  label=$(basename "$(ls "$HOME"/Library/LaunchAgents/*phux*.plist | head -1)" .plist)
  is "what launchd has as $label" "$after" "$(launchctl print "gui/$(id -u)/$label" | sed -nE 's/^[[:space:]]*pid = ([0-9]+)$/\1/p')"
  phux service status
fi
if [ "$red" -ne 0 ]; then
  echo "== the window"; cat "$work/window.says"; cat -v "$work/screen" | cut -c1-400 | tail -15
  echo "== what is left of the old server"
  ps -p "$server" -o pid,lstart,command; ps -p "$shell" -o pid,lstart,command
  phux status; phux ls
  find "$HOME/Library/Application Support/sh.phux" "$HOME/.local/state/phux"* -name '*.log' 2>/dev/null | while read -r log; do echo "-- $log"; tail -40 "$log"; done
fi
[ "$how" = service ] && phux service uninstall
phux server stop --yes >/dev/null 2>&1
[ "$red" -eq 0 ] && echo "ALL OK ($how)" || echo "SOMETHING IS RED ($how)"
exit $red
