#!/usr/bin/env bash
# What a person with a Mac does: OLD from the install script, a server with a pane, a question and an attached window.
# Then `phux update` to NEW, back with `--rollback`, to NEW again and back to OLD by its number. With `service` the server
# is the one of launchd, in the home of this user.
set -uo pipefail
old=$1 new=$2 how=$3 red=0
mac=0; [ "$(uname)" != Darwin ] || mac=1
work="$(cd "$(mktemp -d /tmp/mu.XXXXXX)" && pwd -P)"
for name in $(env | sed -nE 's/^((PHUX|XDG)_[A-Z0-9_]*)=.*/\1/p'); do unset "$name"; done
export SHELL=/bin/sh PHUX_NO_AUTO_LISTEN=1
if [ "$how" = plain ]; then export HOME="$work/home" PHUX_NO_SERVICE=1; mkdir -p "$HOME"; fi
if [ "$mac" = 0 ]; then export XDG_RUNTIME_DIR="$work/run"; mkdir -m 700 "$work/run"; fi
mkdir -p "$HOME/.config/phux"
printf '[defaults]\nshell = "/bin/sh"\n' >"$HOME/.config/phux/config.toml"
bin="$HOME/.local/bin" window=
phux() { "$bin/phux" "$@"; }
ok() { echo "ok    $*"; }
bad() { echo "RED   $*"; red=1; }
is() { if [ "$2" = "$3" ]; then ok "$1: $3"; else bad "$1: $3, and it should be $2"; fi; }
said() { phux status --json | jq -r "$1"; }
soon() { local n=20; until "$@"; do n=$((n - 1)); [ "$n" -gt 0 ] || return 1; sleep 1; done; }
# The file that the process runs, and not what its name says.
runs() { PATH="$PATH:/usr/sbin" lsof -a -p "$1" -d txt -Fn 2>/dev/null | sed -n 's/^n//p' | head -1; }
attached() { phux status --json | jq -r "[.. | .clients? // empty | numbers] | add // 0"; }
size() { wc -c <"$work/screen" | tr -d ' '; }
draws() { tail -c "+$(($1 + 1))" "$work/screen" | grep -aq "$2"; } # SINCE WORD
types() { # WORD: the shell says it with its variable and its number, and the window draws it
  local from; from=$(size)
  phux send-keys work "echo \$x-$1-\$\$" Enter
  shows() { phux snapshot work | grep -q "^kept-$1-$shell"; }
  soon shows "$1" && ok "$1: the variable and the shell $shell are there" || bad "$1: the variable or the shell $shell is gone"
  soon draws "$from" "kept-$1" && ok "$1: the window draws it" || bad "$1: the window does not draw it"
}
is_in() { # WHEN VERSION
  local now; now=$(said .pid)
  is "$1: phux on disk" "phux $2" "$(phux --version)"
  is "$1: version of the server" "$2" "$(said '.version // .server_version // .server.version')"
  is "$1: server process" "$server" "$now"
  echo "--    its file: $(runs "$now")"
  if [ "$mac" = 1 ]; then
    case "$(runs "$now")" in *"/Versions/"*"$2"*"/phux Server.app/"*) ok "$1: it runs from the Server.app of $2" ;; *) bad "$1: it does not run from the Server.app of $2" ;; esac
  fi
  kill -0 "$window" 2>/dev/null || bad "$1: the window is gone"
  is "$1: windows attached" 1 "$(attached)"
  types "$1"
  phux agent questions work | grep -q "Ready-$asked?" && ok "$1: the question is open" || bad "$1: the question is gone"
  phux agent answer work --id "q-$asked" --text yes >/dev/null || bad "$1: the question takes no answer"
  is "$1: its answer" yes "$(phux ask --result "q-$asked" work 2>&1)"
  if [ "$how" = service ]; then
    local label; label=$(basename "$(ls "$HOME"/Library/LaunchAgents/*phux*.plist | head -1)" .plist)
    is "$1: what launchd has as $label" "$now" "$(launchctl print "gui/$(id -u)/$label" | sed -nE 's/^[[:space:]]*pid = ([0-9]+)$/\1/p')"
  fi
}
asks() { asked=$1; phux ask work "Ready-$1?" --id "q-$1" --suggest yes >/dev/null 2>&1 || bad "nothing can be asked"; }
goes() { # WHEN VERSION ARGUMENT...
  local when=$1 to=$2; shift 2
  asks "$when"
  echo "== $when: phux $*"
  phux "$@"; echo "--    it ended with $?"
  sleep 4
  is_in "$when" "$to"
}

curl -fsSL https://phux.sh/install -o "$work/install.sh"
sh "$work/install.sh" --version "$old" --no-modify-path --install-dir "$bin" || exit 1
if [ "$how" = service ]; then phux service install || bad "no service"; sleep 3; phux service status; fi
phux new --json -s work -- /bin/sh >/dev/null || exit 1
phux send-keys work 'x=kept; echo "$$" >"$HOME/shell.pid"; echo $x-first' Enter
# Without -a, `log_user 0` keeps the log empty too.
cat >"$work/window.exp" <<X
set timeout -1
set stty_init "rows 30 cols 100"
log_user 0
log_file -noappend -a "$work/screen"
spawn -noecho "$bin/phux" attach work
expect eof
X
touch "$work/screen"
TERM=xterm-256color expect "$work/window.exp" >"$work/window.says" 2>&1 </dev/null &
window=$!
soon draws 0 kept-first && ok "a window is attached and draws the pane" || bad "the window does not draw the pane"
server=$(said .pid) shell=$(cat "$HOME/shell.pid")
echo "--    server $server, ps: $(ps -o command= -p "$server")"
asks before; is_in before "$old"
goes there "$new" update
goes back "$old" update --rollback
goes again "$new" update
goes by-number "$old" update --version "v$old"

if [ "$red" -ne 0 ]; then
  echo "== the window"; cat "$work/window.says"; cat -v "$work/screen" | cut -c1-400 | tail -15
  echo "== what is left"
  ps -p "$server" -o pid,lstart,command; ps -p "$shell" -o pid,lstart,command
  phux status; phux ls
  find "$HOME/Library/Application Support/sh.phux" "$HOME/.local/state/phux"* -name '*.log' 2>/dev/null | while read -r log; do echo "-- $log"; tail -40 "$log"; done
fi
[ "$how" = service ] && phux service uninstall
phux server stop --yes >/dev/null 2>&1
kill "$window" 2>/dev/null
[ "$red" -eq 0 ] && echo "ALL OK ($how)" || echo "SOMETHING IS RED ($how)"
exit $red
