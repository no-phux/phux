#!/usr/bin/env bash
# A 1.x server of the published build goes on over two updates by install.sh to a phux without 1.x, and what it
# runs is deleted only by the one after its end.
set -euo pipefail
export PHUX_NO_SERVICE=1 PHUX_NO_REPO=1 PHUX_NO_MODIFY_PATH=1 PHUX_NO_UPDATE_CHECK=1
ROOT="$PWD" TARGET=aarch64-apple-darwin
T="$(cd "$(mktemp -d /tmp/two.XXXX)" && pwd -P)"
export HOME="$T/home" SERVED="$T/served" XDG_RUNTIME_DIR="$T/run" SHELL=/bin/sh
mkdir -p "$HOME" "$SERVED" "$T/bin" "$T/run/phux"; chmod 700 "$T/run" "$T/run/phux"
fail() { echo "FAIL: $*" >&2; exit 1; }
bin="$T/cli" versions="$HOME/Library/Application Support/sh.phux/Server/Versions"
one="$T/run/phux/phux.sock"
mkdir -p "$ROOT/.published"

echo "== the published build"
sh scripts/install.sh --channel blood --install-dir "$bin"
cp "$bin/phux" "$ROOT/.published/phux"
ls -l "$versions"
PHUX_SOCKET="$one" "$bin/phux" new --json -s old -- /bin/sh -c 'i=0; while :; do i=$((i+1)); echo "tick $i"; sleep 0.2; done'
pid="$("$bin/phux" --socket "$one" status --json | jq .pid)"
program="$(lsof -a -p "$pid" -d txt -Fn | sed -n 's/^n//p' | grep 'MacOS/phux$')"
echo "server $pid runs $program"
case "$program" in "$versions"/*) ;; *) fail "not from inside a version" ;; esac

cat > "$T/bin/curl" <<'CURL'
#!/bin/sh
out="" url=""
while [ "$#" -gt 0 ]; do
  case "$1" in -o | -O) out="$2"; shift ;; https://*) url="$1" ;; esac
  shift
done
[ -f "$SERVED/${url##*/}" ] || exit 22
if [ -n "$out" ] && [ "$out" != - ]; then cp "$SERVED/${url##*/}" "$out"; else cat "$SERVED/${url##*/}"; fi
CURL
chmod 755 "$T/bin/curl"
label="$(target/release/phux --version | awk '{print $2}')"
bash packaging/make-server-app.sh target/release/phux "$T/app" "${label%%+*}"
update() {
  local sha="$1" archive="phux-blood.$1-$TARGET.tar.gz"
  bash packaging/pack-release.sh --id "blood.$sha" --target "$TARGET" --bin-dir target/release --out-dir "$SERVED" >/dev/null
  bash packaging/make-server-app.sh --pack "$T/app/phux Server.app" "$SERVED" "blood.$sha" "$TARGET" >/dev/null
  jq --indent 2 --arg sha "$sha" --arg digest "$(shasum -a 256 "$SERVED/$archive" | awk '{print $1}')" \
    ".products.phux.sha = \$sha | .products.phux.artifacts[\"$TARGET\"].sha256 = \$digest" \
    packaging/release-manifest/blood.json > "$SERVED/blood.json"
  PATH="$T/bin:/usr/bin:/bin" sh scripts/install.sh --channel blood --install-dir "$bin"
  (cd "$versions" && echo "versions: "*)
}
sees() {
  "$bin/phux" --version
  "$bin/phux" --socket "$one" ls
  "$bin/phux" --socket "$one" snapshot old | tail -2
  PHUX_SOCKET="$one" "$bin/phux" ls >/dev/null
  [[ $("$bin/phux" --socket "$one" status --json | jq .pid) == "$pid" ]] || fail "another server"
  [ -f "$program" ] || fail "its program is gone"
}
for n in 1 2; do
  echo "== update $n"
  update "$(printf "%040d" "$n")"
  sees
done
echo "== what the new phux says of it"
"$bin/phux" ls || true
"$bin/phux" upgrade --all || true
"$bin/phux" --socket "$one" server stop --yes
"$bin/phux" server stop --yes || true
sleep 1
echo "== the update after its end"
update "$(printf "%040d" 3)"
[ ! -e "$program" ] || fail "kept for nobody"
rm -rf "$T"
echo "ok  a 1.x server outlived two updates, and its program was deleted by the third"
