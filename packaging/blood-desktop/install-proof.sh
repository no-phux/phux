#!/usr/bin/env bash
# Installs a packed Phux Blood as a person does, uses it with a server of its own, updates it, goes back and
# removes it, all with the published commands. Goes on after a failure; exits 1 if anything did not work.
#
# usage: install-proof.sh KIT DIST OUT_DIR     KIT is what proof-phux.sh made, DIST holds the app's archive
#
# The archive is the update. What is installed first is the same app under another build's name. SIGNED=1
# wants Apple's certificate and notarization, and that Gatekeeper takes the app. FROM holds the archive of an
# earlier build, to be installed first in its place. RUST_APP names an installed
# app of Rust that must stay as it is, on a Mac. Needs jq, minisign and what linux-proof.sh needs. On a Mac it
# writes to the Applications folder of the person who runs it.
set -uo pipefail
[ "$#" -eq 3 ] || { sed -n '5p' "$0" >&2; exit 2; }
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
mkdir -p "$3"
kit="$(cd "$1" && pwd)" dist="$(cd "$2" && pwd)" out="$(cd "$3" && pwd)"
results="$out/results.txt"
: >"$results"
mac=0
[ "$(uname -s)" != Darwin ] || mac=1
say() { echo "$*" | tee -a "$results"; }
check() { # NAME COMMAND...
  local name=$1 said
  shift
  if said="$("$@" 2>&1)"; then say "ok    $name"; else say "FAIL  $name: $(tail -4 <<<"$said" | tr '\n' ' ' | cut -c1-600)"; fi
}
sum() { if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -c1-64; }

work="$(mktemp -d)" && work="$(cd "$work" && pwd -P)" || exit 2
server=
trap 'if [ -n "$server" ]; then kill "$server" 2>/dev/null; fi; rm -rf "${work:?}"' EXIT
archive="$(find "$dist" -name 'phux-desktop-blood.*.tar.gz')"
stem="$(basename "$archive" .tar.gz)"
[[ $stem =~ ^phux-desktop-blood\.([0-9a-f]{40})-(.*)$ ]] || { echo "install-proof.sh: no archive of the app in $dist" >&2; exit 2; }
new=${BASH_REMATCH[1]} target=${BASH_REMATCH[2]}
old=facefacefacefacefacefacefacefacefaceface old_app=$old
earlier=
if [ -n "${FROM:-}" ]; then
  earlier="$(find "$FROM" -name "phux-desktop-blood.*-$target.tar.gz")"
  old_app="$(basename "$earlier" | cut -d. -f2 | cut -c1-40)"
  [[ $old_app =~ ^[0-9a-f]{40}$ && $old_app != "$new" ]] || { echo "install-proof.sh: no earlier archive of the app in $FROM" >&2; exit 2; }
fi

# --- a channel with two builds ---------------------------------------------------

export SERVED="$work/served"
mkdir -p "$SERVED" "$work/old" "$work/new" "$work/app" "$work/first" "$work/tools"
cat >"$work/tools/curl" <<'CURL'
#!/bin/sh
out=- url=
while [ "$#" -gt 0 ]; do
  case "$1" in -o) out="$2"; shift ;; https://*) url="$1" ;; esac
  shift
done
file="$SERVED/${url##*/}"
[ -f "$file" ] || { echo "curl: (22) The requested URL returned error: 404" >&2; exit 22; }
if [ "$out" = - ]; then cat "$file"; else cp "$file" "$out"; fi
CURL
chmod 755 "$work/tools/curl"
cp "$kit/phux" "$work/old/"
LC_ALL=C perl -pe "s/$old/$new/g" "$kit/phux" >"$work/new/phux"
[ "$mac" -eq 0 ] || codesign --force --sign - "$work/new/phux" 2>/dev/null
chmod 755 "$work"/{old,new}/*
if [ "$mac" -eq 1 ]; then app="Phux Blood.app" build=Contents/Resources/phux-build program=Contents/MacOS/phux-blood
else app=phux-blood build=phux-build program=phux-blood; fi
tar -xzf "$archive" -C "$work/app" --strip-components 1
check "the archive says which build it is" grep -qx "blood.$new" "$work/app/$app/$build"
if [ -n "$earlier" ]; then
  say "      updates from the earlier build $old_app"
  cp "$earlier" "$earlier.sha256" "$SERVED/"
fi
if [ -z "$earlier" ] || [ "$mac" -eq 1 ]; then
  cp -Rp "$work/app/$app" "$work/first/"
  echo "blood.$old" >"$work/first/$app/$build"
  touch -t 202601010000 "$work/first/$app/$build"
  # Changed, it is Apple's no more: only this first one is sealed without a certificate.
  [ "$mac" -eq 0 ] || codesign --force --deep --options runtime --sign - "$work/first/$app" 2>/dev/null
  bash "$here/bundle.sh" pack "$work/first/$app" "blood.$old" "$target" "$SERVED" >/dev/null
fi
cp "$archive" "$archive.sha256" "$SERVED/"
for name in old new; do
  commit=${!name}
  bash "$root/packaging/pack-release.sh" --id "blood.$commit" --target "$target" --bin-dir "$work/$name" --out-dir "$SERVED" >"$work/pack.log" 2>&1 ||
    say "FAIL  pack phux: $(tail -2 "$work/pack.log")"
done
for file in "$SERVED"/*.sha256; do minisign -S -s "$kit/key" -m "$file" -x "$file.minisig" </dev/null >/dev/null; done
version="$("$kit/phux" --version | awk '{ print $2; exit }')"
version="${version%%[+-]*}"
publish() { # COMMIT [APP]: the channel's newest phux, and its newest app or none
  local file="phux-blood.$1-$target.tar.gz"
  jq --arg sha "$1" --arg target "$target" --arg file "$file" --arg digest "$(sum "$SERVED/$file")" --arg version "$version" --arg app "${2:-}" \
    '(if $app == "" then del(.products["phux-blood"]) else .products["phux-blood"] = {version: $version, sha: $app} end) | .products.phux |= (.sha = $sha | .version = $version | .artifacts = {($target): {name: $file, sha256: $digest,
      url: "https://github.com/no-phux/phux/releases/download/blood/\($file)"}})' \
    "$root/packaging/release-manifest/blood.json" >"$SERVED/blood.json"
  minisign -S -s "$kit/key" -m "$SERVED/blood.json" -x "$SERVED/blood.json.minisig" </dev/null >/dev/null
}

# --- a person's computer ---------------------------------------------------------

# What the shell that starts this knows of a phux or a desktop of its own is not for here.
for name in $(env | sed -nE 's/^((PHUX|XDG|DBUS)_[A-Z0-9_]*)=.*/\1/p'); do
  unset "$name"
done
export HOME="$work/home"
mkdir -p "$HOME/.config/phux" "$work/run"
# zsh asks a new person questions first, and would get what is typed here.
printf '[defaults]\nshell = "/bin/sh"\n' >"$HOME/.config/phux/config.toml"
chmod 700 "$work/run"
bin="$HOME/.local/bin"
tools="$(dirname "$(command -v minisign)")"
export PATH="$work/tools:$bin:$PATH" PHUX_SOCKET="$work/run/s" PHUX_NO_SERVICE=1 PHUX_REQUIRE_SIGNATURE=1 SHELL=/bin/sh
# Never another one, which would be the person's own.
phux() { "$bin/phux" "$@"; }
if [ "$mac" -eq 1 ]; then
  if [ -w /Applications ]; then place=/Applications; else place="$HOME/Applications"; fi
  rust="${RUST_APP:-}"
else
  export XDG_RUNTIME_DIR="$work/run"
  place="$HOME/.local/share"
  rust="$place/phux-rune"
  mkdir -p "$rust" "$place/applications"
  echo rust >"$rust/phux-rune"
  sed 's|^Exec=phux-rune|Exec=/bin/sh|' "$root/clients/rune/packaging/sh.phux.rune.desktop" >"$place/applications/sh.phux.rune.desktop"
  xdg-mime default sh.phux.rune.desktop x-scheme-handler/phux
fi
installed="$place/$app"
if [ -e "$installed" ]; then echo "install-proof.sh: $installed is there already" >&2; exit 2; fi
others() { # What there is of the Rust app
  { find "$rust" -type f -print0 | sort -z | xargs -0 cksum; [ "$mac" -eq 1 ] || cat "$place/applications/sh.phux.rune.desktop"; } | cksum
}
[ -z "$rust" ] || before="$(others)"
[ "$mac" -eq 0 ] || check "compile the probe" xcrun swiftc -O -swift-version 5 -o "$work/mac-probe" "$here/mac-probe.swift"
links() { # rust|blood: that app opens them
  local got want
  [ -n "$rust" ] || return 0
  if [ "$mac" -eq 1 ]; then got="$("$work/mac-probe" handler phux)"; else got="$(xdg-mime query default x-scheme-handler/phux)"; fi
  case "$1$mac" in blood1) want="$installed" ;; blood0) want=sh.phux.blood.desktop ;; rust1) want="$rust" ;; *) want=sh.phux.rune.desktop ;; esac
  [ "$got" = "$want" ] || { echo "$got opens them, not $want"; return 1; }
}
is() { # PHUX [APP]: the builds that are installed
  [ "$(cat "$installed/$build")" = "blood.${2:-$1}" ] && LC_ALL=C grep -aqF "$1" "$bin/phux"
}
use() { # NAME: a window, typing, pictures
  local proof="$here/linux-proof.sh" what="$installed/$program"
  if [ "$mac" -eq 1 ]; then proof="$here/mac-proof.sh" what="$installed"; fi
  bash "$proof" "$what" "$out/$1" --socket "$PHUX_SOCKET" >"$out/$1.log" 2>&1
  sed -nE "s/^(ok    |FAIL  |      )/\1$1: /p" "$out/$1/results.txt" | tee -a "$results"
}
sessions() { phux ls 2>&1 | grep -q proof; }

installer="$kit/install.sh"
if [ "$mac" -eq 1 ]; then
  publish "$old" "$old"
  if env PATH="$work/tools:$bin:$tools:/usr/bin:/bin:/usr/sbin:/sbin" sh "$kit/install.sh" --app --channel blood >"$out/ad-hoc.txt" 2>&1; then
    say "FAIL  the installer takes an app that is only sealed ad hoc"
  fi
  check "an app that is only sealed ad hoc is refused, and that is said" grep -q 'Apple has not notarized this Phux Blood as ours; nothing was installed' "$out/ad-hoc.txt"
  check "and nothing of it is there" bash -c '! [ -e "$1" ] && ! [ -e "$2" ]' _ "$installed" "$bin/phux"
  if [ "${SIGNED:-0}" != 1 ] || [ -z "$earlier" ]; then
    installer="$kit/install-unsigned.sh"
    say "      the first app is sealed ad hoc: a copy of the installer goes on without its question to Apple"
  fi
fi
publish "$old" "$old_app"
# The line of the page, as a person copies it. The installer that it gets is the kit's.
line="$(grep -E '^curl .*--app --channel blood$' "$root/docs/blood-desktop.md")"
cp "$installer" "$SERVED/install.sh"
say "      $line"
check "install it with the line of docs/blood-desktop.md" env PATH="$work/tools:$bin:$tools:/usr/bin:/bin:/usr/sbin:/sbin" bash -o pipefail -c "${line:?}"
check "the app and phux are of one build" is "$old" "$old_app"
check "the Rust app still opens phux:// links" links rust
[ "$mac" -eq 1 ] || check "the menu shows Phux Blood" grep -qx 'Name=Phux Blood' "$place/applications/sh.phux.blood.desktop"
"$bin/phux" server >"$out/server.log" 2>&1 &
server=$!
for _ in $(seq 100); do phux ls >/dev/null 2>&1 && break; sleep 0.1; done
check "start a session" "$bin/phux" new --json -s proof -- /bin/sh

check "the person gives it the links" "$installed/$program" --open-links
check "Phux Blood opens phux:// links" links blood
[ -z "$rust" ] || check "and gives them back" "$installed/$program" --open-links sh.phux.rune
check "the Rust app opens them again" links rust

updates() { # FILE ARGUMENT...
  local file="$out/$1"
  shift
  phux update "$@" >"$file" 2>&1 || say "FAIL  phux update $*: $(tail -3 "$file" | tr '\n' ' ')"
}
# A release has the app some minutes after phux.
publish "$new" "$old_app"
updates update-phux.txt
check "phux alone is new until the app is there too" is "$new" "$old_app"
check "it knows which build it put aside" jq -e --arg sha "$old" ".sha == \$sha" "$bin/.phux-update-backup/manifest.json"
publish "$new" "$new"
updates check.txt --check
check "phux update --check says that there is a newer app" grep -q 'a newer Phux Blood is ready' "$out/check.txt"
updates update.txt
check "phux update brings the app, and says so" grep -q 'Phux Blood updated' "$out/update.txt"
check "both are the new build" is "$new"
check "the session goes on" sessions
check "the update did not take the links" links rust
# The new build, which nobody has opened here before. The one of before went through this when it was new.
use updated
if [ "$mac" -eq 1 ]; then
  xattr -w com.apple.quarantine "0081;00000000;Safari;" "$installed"
  spctl --assess --type execute --verbose=4 "$installed" >"$out/gatekeeper.txt" 2>&1
  sed 's/^/      Gatekeeper: /' "$out/gatekeeper.txt" | tee -a "$results"
  if [ "${SIGNED:-0}" = 1 ]; then
    check "Gatekeeper takes it" grep -q 'source=Notarized Developer ID' "$out/gatekeeper.txt"
    check "its notarization is with it, for a Mac without a network" xcrun stapler validate "$installed"
  else
    say "      not shown here: that Gatekeeper takes it, as this build has no certificate"
  fi
  xattr -d com.apple.quarantine "$installed"
fi

updates rollback.txt --rollback
check "phux update --rollback says that the app went back" grep -q "Phux Blood went back" "$out/rollback.txt"
check "both are the old build again" is "$old" "$old_app"
check "the session goes on after it" sessions
check "the app of before starts" "$installed/$program" --version
updates update-again.txt
check "and both can be updated once more" is "$new"

# As a person has it: nobody names a socket. A server of 2.0 is only for who does.
(
  unset PHUX_SOCKET
  export XDG_RUNTIME_DIR="$work/unnamed"
  mkdir -m 700 "$XDG_RUNTIME_DIR"
  screen=(env)
  [ "$mac" -eq 1 ] || screen=(xvfb-run -a)
  # shellcheck disable=SC2016 # expands in the sh
  "${screen[@]}" sh -c 'echo $$ >"$1"; exec "$2"' _ "$work/unnamed.pid" "$installed/$program" >"$out/unnamed.log" 2>&1 &
  for _ in $(seq 200); do [ ! -S "$XDG_RUNTIME_DIR/phux/phux.sock" ] || break; sleep 0.2; done
  check "the app starts a server where a 1.x one is" phux --socket "$XDG_RUNTIME_DIR/phux/phux.sock" ls
  updates unnamed-back.txt --rollback
  updates unnamed-update.txt
  kill "$(cat "$work/unnamed.pid")"
  wait
  phux server stop --yes >>"$out/unnamed.log" 2>&1
)
check "neither the app nor an update started one of 2.0" bash -c '! find "$1" \( -name "phux2*" -o -name "*.two" \) | grep .' _ "$work"
check "and both are the new build" is "$new"
publish "$new"
updates taken-back.txt
check "phux update says when the channel has no app any more" grep -q 'has no Phux Blood now' "$out/taken-back.txt"
check "and leaves both as they are" is "$new"

# As docs/install-options.md says it.
rm -rf "${place:?}/${app:?}" "${place:?}/.phux-blood-previous"
[ "$mac" -eq 1 ] || rm -f "${place:?}/applications/sh.phux.blood.desktop"
check "nothing of it stays" bash -c '! find "$1" -maxdepth 2 -iname "*phux*blood*" | grep .' _ "$place"
[ -z "$rust" ] || check "the Rust app has every file as before" test "$(others)" = "$before"
check "the session goes on without it" sessions
updates update-without.txt
check "phux update no longer speaks of it" bash -c '! grep -i "phux blood" "$1"' _ "$out/update-without.txt"
if grep -q '^FAIL' "$results"; then exit 1; fi
