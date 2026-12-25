#!/usr/bin/env bash
# The real blood channel, as a person has it: `before` installs and uses what is published, `after` updates it.
# usage: real.sh before|after OUT_DIR
set -uo pipefail
step=$1; mkdir -p "$2"; out="$(cd "$2" && pwd)"; root="$(pwd)"; here="$root/packaging/blood-desktop"
mac=0; [ "$(uname -s)" = Darwin ] && mac=1
results="$out/results.txt"; : >"$results"
say() { echo "$*" | tee -a "$results"; }
check() { local name=$1 said; shift; if said="$("$@" 2>&1)"; then say "ok    $name"; else say "FAIL  $name: $(tail -3 <<<"$said" | tr '\n' ' ' | cut -c1-400)"; fi; }
for name in $(env | sed -nE 's/^((PHUX|XDG|DBUS)_[A-Z0-9_]*)=.*/\1/p'); do unset "$name"; done
H=/tmp/phux-real; export HOME="$H/home"; mkdir -p "$HOME/.config/phux" "$H/run"; chmod 700 "$H/run"
bin="$HOME/.local/bin"; export PATH="$bin:$PATH" PHUX_SOCKET="$H/run/s" PHUX_NO_SERVICE=1 SHELL=/bin/sh
if [ "$mac" = 1 ]; then place=/Applications app="Phux Blood.app" build=Contents/Resources/phux-build program=Contents/MacOS/phux-blood
else export XDG_RUNTIME_DIR="$H/run"; place="$HOME/.local/share" app=phux-blood build=phux-build program=phux-blood; fi
installed="$place/$app"
phux() { "$bin/phux" "$@"; }
use() { local proof="$here/linux-proof.sh" what="$installed/$program"; if [ "$mac" = 1 ]; then proof="$here/mac-proof.sh" what="$installed"; fi
  bash "$proof" "$what" "$out/$1" --socket "$PHUX_SOCKET" >"$out/$1.log" 2>&1; sed -nE "s/^(ok    |FAIL  |      )/\1$1: /p" "$out/$1/results.txt" | tee -a "$results"; }
serve() { phux server >"$out/server.log" 2>&1 & for _ in $(seq 100); do phux ls >/dev/null 2>&1 && break; sleep 0.1; done; }
sessions() { phux ls 2>&1 | grep -q proof; }
restored() { for _ in $(seq 100); do sessions && return; sleep 0.1; done; return 1; }
builds() { say "      $1: $(phux --version | head -1); app $(cat "$installed/$build")"; }
gate() { [ "$mac" = 1 ] || return 0; xattr -w com.apple.quarantine "0081;00000000;Safari;" "$installed"
  spctl --assess --type execute --verbose=4 "$installed" >"$out/gatekeeper.txt" 2>&1; sed 's/^/      Gatekeeper: /' "$out/gatekeeper.txt" | tee -a "$results"
  check "Gatekeeper takes it" grep -q 'source=Notarized Developer ID' "$out/gatekeeper.txt"; xattr -d com.apple.quarantine "$installed"; }
case $step in
  before)
    printf '[defaults]\nshell = "/bin/sh"\n' >"$HOME/.config/phux/config.toml"
    line="$(curl -fsSL https://raw.githubusercontent.com/no-phux/phux/BLOOD/docs/blood-desktop.md | grep -E '^curl .*--app --channel blood$')"
    say "      $line"
    bash -o pipefail -c "${line:?}" >"$out/install.txt" 2>&1 || say "FAIL  install"
    sed 's/^/      /' "$out/install.txt" | tee -a "$results"
    builds installed
    serve; check "start a session" phux new --json -s proof -- /bin/sh
    use installed; gate
    phux kill --server >/dev/null 2>&1
    what=(tmp/phux-real); [ "$mac" = 0 ] || what=(private/tmp/phux-real "Applications/Phux Blood.app")
    tar --exclude '*/phux-real/run' -C / -cf "$out/person.tar" "${what[@]}"
    ;;
  after)
    tar -C / -xpf "$out/person.tar"; rm -f "$out/person.tar"; mkdir -p "$H/run"; chmod 700 "$H/run"
    had="$(cat "$installed/$build")"; builds before
    serve; check "the session of before is back" restored
    use installed
    phux update --check >"$out/check.txt" 2>&1; check "phux update --check names the newer app" grep -q 'a newer Phux Blood is ready' "$out/check.txt"
    phux update >"$out/update.txt" 2>&1 || say "FAIL  phux update"; sed 's/^/      /' "$out/update.txt" | tee -a "$results"
    check "it says that it brought the app" grep -q 'Phux Blood updated' "$out/update.txt"
    builds updated; check "the app is another build" [ "$(cat "$installed/$build")" != "$had" ]; now="$(cat "$installed/$build")"
    check "the session goes on" sessions
    use updated; gate
    phux update >"$out/again.txt" 2>&1; sed 's/^/      /' "$out/again.txt" | tee -a "$results"
    phux update --rollback >"$out/rollback.txt" 2>&1; sed 's/^/      /' "$out/rollback.txt" | tee -a "$results"
    builds "rolled back"; check "the app of before is back" [ "$(cat "$installed/$build")" = "$had" ]
    phux update >"$out/onward.txt" 2>&1; builds onward; check "and updated once more" [ "$(cat "$installed/$build")" = "$now" ]
    check "the session goes on after all" sessions
    phux kill --server >/dev/null 2>&1
    ;;
esac
! grep -q '^FAIL' "$results"
