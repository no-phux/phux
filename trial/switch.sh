#!/usr/bin/env bash
# The switch as a person on a Mac meets it: 1.x with a login service, `phux update`, a new login, and back.
# On a machine of the CI, which is thrown away. Says what is seen; it judges nothing.
# usage: switch.sh OLD_CLI NEW_CLI OLD_DESK NEW_DESK OUT     (the folders of the four archives)
set +e -uo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)" out="$5"
work="$(mktemp -d)"; work="$(cd "$work" && pwd -P)"
mkdir -p "$out" "$work"/{kit,tools,served,bin} ~/.local/bin ~/.config/phux
target=aarch64-apple-darwin
head1() { echo; echo "=== $(date +%T) $*"; }
one() { find "$1" -name "$2" | head -1; }
minisign -G -E -W -f -p "$work/kit/key.pub" -s "$work/kit/key" >/dev/null 2>&1 || minisign -G -W -f -p "$work/kit/key.pub" -s "$work/kit/key" >/dev/null
key="$(tail -n 1 "$work/kit/key.pub")" own="$(sed -nE "s/^RELEASE_KEYS='([^ ']+).*/\1/p" "$root/scripts/install.sh")"
certificate="$(sed -nE "s/.*'-R=identifier \"sh\.phux\.blood\"( and .*)' --check-notarization.*/\1/p" "$root/scripts/install.sh")"
over() { OLD=$2 NEW=$3 LC_ALL=C perl -0777 -pi -e 's/\Q$ENV{OLD}\E/$ENV{NEW}/g or warn "not in phux: $ENV{OLD}\n"' "$1"; }
take() { # ARCHIVE NAME: a phux that takes the key made here, and an app without a certificate
  tar -xzOf "$1" "$(basename "$1" .tar.gz)/phux" >"$work/kit/$2"; chmod 755 "$work/kit/$2"
  over "$work/kit/$2" "$own" "$key"
  over "$work/kit/$2" "$certificate" "$(printf '%*s' "${#certificate}" '')"
  over "$work/kit/$2" --check-notarization --verbose=0000000001
  codesign --force --sign - "$work/kit/$2" 2>/dev/null
}
take "$(one "$1" 'phux-blood.*.tar.gz')" old; take "$(one "$2" 'phux-blood.*.tar.gz')" new
new="$(basename "$(one "$2" 'phux-blood.*.tar.gz')" | cut -d. -f2 | cut -c1-40)"
cat >"$work/tools/curl" <<'C'
#!/bin/sh
out=- url=
while [ "$#" -gt 0 ]; do case "$1" in -o) out="$2"; shift ;; https://*) url="$1" ;; esac; shift; done
file="$SERVED/${url##*/}"; [ -f "$file" ] || { echo "curl: (22) 404" >&2; exit 22; }
if [ "$out" = - ]; then cat "$file"; else cp "$file" "$out"; fi
C
chmod 755 "$work/tools/curl"; export SERVED="$work/served"
cp "$work/kit/new" "$work/bin/phux"
bash "$root/packaging/pack-release.sh" --id "blood.$new" --target "$target" --bin-dir "$work/bin" --out-dir "$SERVED" >/dev/null 2>&1
cp "$(one "$4" '*.tar.gz')" "$(one "$4" '*.tar.gz.sha256')" "$SERVED/"
file="phux-blood.$new-$target.tar.gz" version="$("$work/kit/new" --version | awk '{print $2; exit}')"; version="${version%%[+-]*}"
jq --arg sha "$new" --arg t "$target" --arg f "$file" --arg d "$(shasum -a 256 "$SERVED/$file" | cut -c1-64)" --arg v "$version" \
  '.products["phux-blood"] = {version: $v, sha: $sha} | .products.phux |= (.sha=$sha | .version=$v | .artifacts={($t):{name:$f,sha256:$d,url:"https://github.com/no-phux/phux/releases/download/blood/\($f)"}})' \
  "$root/packaging/release-manifest/blood.json" >"$SERVED/blood.json"
for f in "$SERVED"/*.sha256 "$SERVED/blood.json"; do minisign -S -s "$work/kit/key" -m "$f" -x "$f.minisig" </dev/null >/dev/null; done

for name in $(env | sed -nE 's/^(PHUX_[A-Z0-9_]*)=.*/\1/p'); do unset "$name"; done
export PATH="$work/tools:$HOME/.local/bin:/usr/bin:/bin:/usr/sbin:/sbin" SHELL=/bin/zsh PHUX_NO_AUTO_LISTEN=1
cp "$work/kit/old" ~/.local/bin/phux; echo blood > ~/.local/bin/.phux-channel
touch ~/.zshrc; printf '[defaults]\nshell = "/bin/zsh"\n\n[policy]\nmode = "paired"\n\n[audit]\nreads = "full"\n' > ~/.config/phux/config.toml
mkdir -p ~/Applications; tar -xzf "$(one "$3" '*.tar.gz')" -C ~/Applications --strip-components 1; (cd ~/Applications && pwd -P) > ~/.local/bin/.phux-blood-app
for a in claude codex pi; do printf '#!/bin/bash\ni=0; while :; do i=$((i+1)); echo "%s step $i"; read -t 2 l; done\n' $a > ~/.local/bin/$a; chmod +x ~/.local/bin/$a; done

servers() { ps -axo pid,etime,command | grep '[p]hux server' | cut -c1-200; launchctl list | grep -i phux; lsof -nP -iUDP:18791 2>/dev/null | tail -n +2; ls "$(dirname "$old_socket")"; }
steps() { "$work/kit/old" --socket "$old_socket" snapshot "$agent" 2>&1 | grep step | tail -1; }
label() { launchctl list | awk '/phux/ {print $3; exit}'; }

head1 "1.x with a service at login"
phux service install --quic 127.0.0.1:18791 2>&1 | head -8
for _ in $(seq 50); do phux ls >/dev/null 2>&1 && break; sleep 0.3; done
old_socket="$(phux status --json | jq -r .socket)"; echo "$old_socket"
for s in web api infra docs notes play; do mkdir -p ~/$s; phux new --json -s $s -c ~/$s >/dev/null; for _ in 1 2 3 4; do phux spawn --session $s -c ~/$s >/dev/null; done; done
sleep 1; for x in "web claude" "api codex" "infra pi" "docs vim"; do set -- $x; phux send-keys $1 $2 Enter; done
agent="$(phux agent list 2>/dev/null | awk '/claude/ {print $1; exit}')"; agent="${agent:-web}"
phux ls; phux service status | head -12; servers
cat "$HOME"/Library/LaunchAgents/*phux*.plist | sed -n 1,60p
app="$HOME/Applications/Phux Blood.app/Contents/MacOS/phux-blood"; "$app" >"$out/app-old.log" 2>&1 & old_app=$!; sleep 8; screencapture -x "$out/1-before.png"

head1 "phux update"
phux update; sleep 3; steps; servers; screencapture -x "$out/2-updated.png"
head1 "phux ls, before anything of 2.0 runs"; phux ls; phux status
head1 "the app is opened again"
kill $old_app; "$app" >"$out/app-new.log" 2>&1 & new_app=$!; sleep 8; screencapture -x "$out/3-app-again.png"; phux ls; phux status; phux service status | head -8; servers
head1 "back while both run"
phux update --rollback; sleep 3; steps; servers; phux ls
head1 "and forward again"; phux update | tail -3; sleep 2; steps; phux ls 2>&1 | tail -4
head1 "a new login: the service is started anew, all else is gone"
kill $new_app; for i in $(pgrep -f 'phux server --socket'); do kill "$i"; done; sleep 1
l="$(label)"; launchctl bootout "gui/$(id -u)/$l"; sleep 2; launchctl bootstrap "gui/$(id -u)" "$HOME"/Library/LaunchAgents/*phux*.plist; sleep 4
servers; phux ls; phux service status | head -8; tail -8 "$(phux status --json 2>/dev/null | jq -r '.server_log // empty')" 2>/dev/null; tail -8 ~/Library/Logs/phux/*.log ~/.local/state/phux/server.log 2>/dev/null
head1 "programs that end with the server"
for i in 1 2 3; do phux new --json -s job$i -- sleep 8888 >/dev/null; done; phux ls | tail -4
launchctl bootout "gui/$(id -u)/$l"; for i in $(pgrep -f 'sleep 8888'); do kill "$i"; done; sleep 2; launchctl bootstrap "gui/$(id -u)" "$HOME"/Library/LaunchAgents/*phux*.plist; sleep 4; phux ls | tail -4
head1 "back when 2.0 is what the service runs"
phux new --json -s last -- sleep 7777 >/dev/null; phux update --rollback; sleep 4; servers; phux ls; pgrep -fl 'sleep 7777'; tail -4 ~/.local/state/phux/server.log 2>/dev/null
exit 0
