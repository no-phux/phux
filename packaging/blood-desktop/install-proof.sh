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
server= two=
trap 'for pid in $server $two; do kill "$pid" 2>/dev/null; done; rm -rf "${work:?}"' EXIT
archive="$(find "$dist" -name 'phux-desktop-*.tar.gz')"
stem="$(basename "$archive" .tar.gz)"
[[ $stem =~ ^phux-desktop-(next|blood)\.([0-9a-f]{40})-(.*)$ ]] || { echo "install-proof.sh: no archive of the app in $dist" >&2; exit 2; }
channel=${BASH_REMATCH[1]} new=${BASH_REMATCH[2]} target=${BASH_REMATCH[3]}
old=facefacefacefacefacefacefacefacefaceface old_app=$old
earlier=
if [ -n "${FROM:-}" ]; then
  earlier="$(find "$FROM" -name "phux-desktop-$channel.*-$target.tar.gz")"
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
# With an earlier phux that people have, its server is updated.
cp "$kit/phux" "$work/old/phux"
[ ! -f "$kit/earlier" ] || cp "$kit/earlier" "$work/old/phux"
LC_ALL=C perl -pe "s/$old/$new/g" "$kit/phux" >"$work/new/phux"
[ "$mac" -eq 0 ] || codesign --force --sign - "$work/new/phux" 2>/dev/null
chmod 755 "$work"/{old,new}/*
if [ "$mac" -eq 1 ]; then app="Phux Blood.app" build=Contents/Resources/phux-build program=Contents/MacOS/phux-blood
else app=phux-blood build=phux-build program=phux-blood; fi
tar -xzf "$archive" -C "$work/app" --strip-components 1
check "the archive says which build it is" grep -qx "$channel.$new" "$work/app/$app/$build"
if [ -n "$earlier" ]; then
  say "      updates from the earlier build $old_app"
  cp "$earlier" "$earlier.sha256" "$SERVED/"
fi
if [ -z "$earlier" ] || [ "$mac" -eq 1 ]; then
  cp -Rp "$work/app/$app" "$work/first/"
  echo "$channel.$old" >"$work/first/$app/$build"
  touch -t 202601010000 "$work/first/$app/$build"
  # Changed, it is Apple's no more: only this first one is sealed without a certificate.
  [ "$mac" -eq 0 ] || codesign --force --deep --options runtime --sign - "$work/first/$app" 2>/dev/null
  bash "$here/bundle.sh" pack "$work/first/$app" "$channel.$old" "$target" "$SERVED" >/dev/null
fi
cp "$archive" "$archive.sha256" "$SERVED/"
for name in old new; do
  commit=${!name}
  bash "$root/packaging/pack-release.sh" --id "$channel.$commit" --target "$target" --bin-dir "$work/$name" --out-dir "$SERVED" >"$work/pack.log" 2>&1 ||
    say "FAIL  pack phux: $(tail -2 "$work/pack.log")"
  [ "$mac" -eq 1 ] || continue
  # A Mac's server runs from an app of its own.
  { bash "$root/packaging/make-server-app.sh" "$work/$name/phux" "$work/server-$name" 2.0.0 &&
    bash "$root/packaging/make-server-app.sh" --pack "$work/server-$name/phux Server.app" "$SERVED" "$channel.$commit" "$target"; } >"$work/pack.log" 2>&1 ||
    say "FAIL  pack the server of phux: $(tail -2 "$work/pack.log")"
done
for file in "$SERVED"/*.sha256; do minisign -S -s "$kit/key" -m "$file" -x "$file.minisig" </dev/null >/dev/null; done
publish() { # COMMIT [APP]: the channel's newest phux, and its newest app or none
  local file="phux-$channel.$1-$target.tar.gz" version name=new
  [ "$1" = "$new" ] || name=old
  version="$("$work/$name/phux" --version | awk '{ print $2; exit }')"
  version="${version%%[+-]*}"
  jq --arg sha "$1" --arg channel "$channel" --arg target "$target" --arg file "$file" --arg digest "$(sum "$SERVED/$file")" --arg version "$version" --arg app "${2:-}" \
    '(if $app == "" then del(.products["phux-blood"]) else .products["phux-blood"] = {version: $version, sha: $app} end) | .products.phux |= (.sha = $sha | .version = $version | .artifacts = {($target): {name: $file, sha256: $digest,
      url: "https://github.com/no-phux/phux/releases/download/\($channel)/\($file)"}})' \
    "$root/packaging/release-manifest/$channel.json" >"$SERVED/$channel.json"
  minisign -S -s "$kit/key" -m "$SERVED/$channel.json" -x "$SERVED/$channel.json.minisig" </dev/null >/dev/null
}

# --- a person's computer ---------------------------------------------------------

# What the shell that starts this knows of a phux or a desktop of its own is not for here.
for name in $(env | sed -nE 's/^((PHUX|XDG|DBUS)_[A-Z0-9_]*)=.*/\1/p'); do
  unset "$name"
done
export HOME="$work/home"
mkdir -p "$HOME/.config/phux" "$work/run"
# What counts in the server of 2.0 below must not outgrow what is kept of it.
# zsh asks a new person questions first, and would get what is typed here.
printf '[defaults]\nshell = "/bin/sh"\nhistory-bytes = 67108864\n' >"$HOME/.config/phux/config.toml"
chmod 700 "$work/run"
bin="$HOME/.local/bin"
tools="$(dirname "$(command -v minisign)")"
export XDG_RUNTIME_DIR="$work/run" PATH="$work/tools:$bin:$PATH" PHUX_SOCKET="$work/run/s" PHUX_NO_SERVICE=1 PHUX_REQUIRE_SIGNATURE=1 SHELL=/bin/sh
# Never another one, which would be the person's own.
phux() { "$bin/phux" "$@"; }
if [ "$mac" -eq 1 ]; then
  if [ -w /Applications ]; then place=/Applications; else place="$HOME/Applications"; fi
  rust="${RUST_APP:-}"
else
  place="$HOME/.local/share"
  rust="$place/phux-rune"
  mkdir -p "$rust" "$place/applications"
  echo rust >"$rust/phux-rune"
  sed 's|^Exec=phux-rune|Exec=/bin/sh|' "$root/packaging/blood-desktop/sh.phux.rune.desktop" >"$place/applications/sh.phux.rune.desktop"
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
  [ "$(cat "$installed/$build")" = "$channel.${2:-$1}" ] && LC_ALL=C grep -aqF "$1" "$bin/phux"
}
use() { # NAME: a window, typing, pictures, with a server of 2.0 of its own
  local proof="$here/linux-proof.sh" what="$installed/$program" socket="$work/run/$1"
  if [ "$mac" -eq 1 ]; then proof="$here/mac-proof.sh" what="$installed"; fi
  check "$1: a server for it" phux --socket "$socket" new --json -s typed -- /bin/sh
  bash "$proof" "$what" "$out/$1" --socket "$socket" >"$out/$1.log" 2>&1
  sed -nE "s/^(ok    |FAIL  |      )/\1$1: /p" "$out/$1/results.txt" | tee -a "$results"
  check "$1: its server stops" phux --socket "$socket" server stop --yes
}
sessions() { phux ls 2>&1 | grep -q proof; }
# On a Mac only a path leads to the program of a server of 1.x, and the update put another one there.
goes_on() { sessions || { [ "$mac" -eq 1 ] && kill -0 "$server" && { ! phux ls 2>&1; } | grep 'phux update --channel stable --version'; }; }

installer="$kit/install.sh"
# The installer takes next for blood. Here it puts the build there from which people come.
[ "$channel" != blood ] || sed -i.now '/^if \[ "$channel" = blood \]/,/^fi$/d' "$kit"/install{,-unsigned}.sh
if [ "$mac" -eq 1 ]; then
  publish "$old" "$old"
  if env PATH="$work/tools:$bin:$tools:/usr/bin:/bin:/usr/sbin:/sbin" sh "$kit/install.sh" --app --channel "$channel" >"$out/ad-hoc.txt" 2>&1; then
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
# The line of the page, as a person copies it, for this channel. The installer that it gets is the kit's.
line="$(grep -E '^curl .*/install .*--app$' "$root/docs/blood-desktop.md") --channel $channel"
cp "$installer" "$SERVED/install"
say "      $line"
check "install it with the line of docs/blood-desktop.md" env PATH="$work/tools:$bin:$tools:/usr/bin:/bin:/usr/sbin:/sbin" bash -o pipefail -c "${line:?}"
check "the app and phux are of one build" is "$old" "$old_app"
check "the Rust app still opens phux:// links" links rust
[ "$mac" -eq 1 ] || check "the menu shows Phux Blood" grep -qx 'Name=Phux Blood' "$place/applications/sh.phux.blood.desktop"
"$bin/phux" server >"$out/server.log" 2>&1 &
server=$!
for _ in $(seq 100); do phux ls >/dev/null 2>&1 && break; sleep 0.1; done
check "start a session" "$bin/phux" new --json -s proof -- /bin/sh

# --- a server of 2.0 of the same installation ------------------------------------

# Where phux looks for it by itself, so an update has to find it.
two() { "$bin/phux" --socket "$XDG_RUNTIME_DIR/phux/phux2.sock" "$@"; }
two_pid() { two status --json | jq -er .pid; }
until_ok() { # COMMAND...: it may take 20 seconds
  local tries=100
  until "$@"; do tries=$((tries - 1)); [ "$tries" -gt 0 ] || return 1; sleep 0.2; done
}
shows() { two snapshot "$1" | grep -qx "$2"; }
says() { # SESSION WORD: a command there says it
  two send-keys "$1" "echo ${2:0:1}''${2:1}" Enter && until_ok shows "$1" "$2"
}
falls() { # As when the power goes: nothing is said to it.
  local pid
  pid="$(two_pid)" && [ "$pid" -gt 1 ] && kill -KILL "$pid"
}
counted() { two snapshot --scrollback counts | sed 's/ *$//' | grep -xE '[0-9]+'; }
no_gap() { # and further than at the last look
  local n
  n="$(counted | awk '$1 != NR { print "after " NR - 1 " comes " $1; exit 1 } END { if (NR) print NR }')" || { echo "$n"; return 1; }
  [ "${n:-0}" -gt "$(cat "$work/count" 2>/dev/null || echo 0)" ] || { echo "it stands at ${n:-nothing}"; return 1; }
  echo "$n" >"$work/count"
}
label() { "$1" --version | awk '{ print $2; exit }'; }
serves() { [ "$(two whoami --json | jq -r .server_version | awk '{ print $NF }')" = "$(label "$bin/phux")" ]; }
# A copy of the new build calls itself the same, so nobody could tell which of the two serves.
labels=differ
if [ "$(label "$work/old/phux")" = "$(label "$work/new/phux")" ]; then
  labels=same
  say "      not shown here: an update of the server of 2.0 from another build"
else
  say "      the server of 2.0 is updated from $(label "$work/old/phux")"
fi
two_goes_on() { # WHEN [refused]: the same server, with what counts in it, and of the build that is installed now
  [ -n "${2:-}" ] || [ "$labels" = same ] || check "$1, the server of 2.0 is of the build that is installed" until_ok serves
  check "$1, it is the same server" test "$(two_pid)" = "${two:-none}"
  check "$1, what counts in it has lost no number" until_ok no_gap
}
check "the installed phux starts a server of 2.0" two new --json -s works -- /bin/sh
check "a command runs in it" says works runs
check "a program counts in it" two new --json -s counts -- /bin/sh -c 'i=0; while :; do i=$((i+1)); echo $i; sleep 0.02; done'
two="$(two_pid)"
two_goes_on "before an update"
[ "$mac" -eq 0 ] || check "it runs from its app" bash -c 'ps -o command= -p "$1" | grep -F "/Versions/Current/phux Server.app/"' _ "$two"

check "the person gives it the links" "$installed/$program" --open-links
check "Phux Blood opens phux:// links" links blood
[ -z "$rust" ] || check "and gives them back" "$installed/$program" --open-links sh.phux.rune
check "the Rust app opens them again" links rust

updates() { # FILE ARGUMENT...
  local file="$out/$1"
  shift
  phux update "$@" >"$file" 2>&1 || say "FAIL  phux update $*: $(tail -3 "$file" | tr '\n' ' ')"
}
upgrades() { # WHEN: what phux update did was asked by the phux of before, and this is the new one
  check "$1, the new phux takes the server of 2.0 over by itself" two upgrade
  two_goes_on "after that"
}
# What is called blood now goes on to next by itself, so there is no way to this build from such a one.
if [ "$channel" = blood ] && ! phux update --help | grep -q 'next, blood, lts'; then
  say "      not shown here: an update from the build of blood that is out, as that one follows next"
  use installed
  if grep -q '^FAIL' "$results"; then exit 1; fi
  exit 0
fi
if [ "$channel" != blood ]; then
  # A release has the app some minutes after phux.
  publish "$new" "$old_app"
  updates update-phux.txt
  two_goes_on "after phux update"
  upgrades "after phux update"
  check "phux alone is new until the app is there too" is "$new" "$old_app"
  check "it knows which build it put aside" jq -e --arg sha "$old" ".sha == \$sha" "$bin/.phux-update-backup/manifest.json"
fi
publish "$new" "$new"
updates check.txt --check
check "phux update --check says that there is a newer app" grep -q 'a newer Phux Blood is ready' "$out/check.txt"
updates update.txt
check "phux update brings the app, and says so" grep -q 'Phux Blood updated' "$out/update.txt"
check "both are the new build" is "$new"
check "the session goes on" goes_on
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
# A build of before may not read what a later one hands over. Then the server says so, and goes on. Any other
# refusal is a fault. This branch goes when the build that is out writes what the one before it reads.
if grep -q 'phux2.sock: the running server refused the handoff: .*cannot resume this server' "$out/rollback.txt"; then
  say "      the server of 2.0 stays with the new build: $(grep 'phux2.sock: ' "$out/rollback.txt")"
  two_goes_on "after the way back" refused
else
  two_goes_on "after the way back"
fi
check "the session goes on after it" sessions
check "the app of before starts" "$installed/$program" --version
updates update-again.txt
check "and both can be updated once more" is "$new"
two_goes_on "after the second update"
upgrades "after the second update"
check "no server is said to go on with the old phux" bash -c '! grep -l "went on with the old one" "$1"/*update*.txt' _ "$out"
check "the server of 2.0 falls" falls
check "the next command starts it again" two new --json -s next -- /bin/sh
was=$two two="$(two_pid)"
check "it is another server" bash -c '[ -n "$1" ] && [ "$1" != "$2" ]' _ "$two" "$was"
check "the shell of before starts again by itself" until_ok two send-keys works Enter
check "and runs a command" says works again
check "the server of 2.0 is stopped" two server stop --yes
two_pid >/dev/null 2>&1 || two=

# As a person has it: nobody names a socket.
(
  unset PHUX_SOCKET
  export XDG_RUNTIME_DIR="$work/unnamed"
  mkdir -m 700 "$XDG_RUNTIME_DIR"
  screen=(env)
  [ "$mac" -eq 1 ] || screen=(xvfb-run -a)
  # shellcheck disable=SC2016 # expands in the sh
  "${screen[@]}" sh -c 'echo $$ >"$1"; exec "$2"' _ "$work/unnamed.pid" "$installed/$program" >"$out/unnamed.log" 2>&1 &
  for _ in $(seq 200); do [ ! -S "$XDG_RUNTIME_DIR/phux/phux2.sock" ] || break; sleep 0.2; done
  check "the app starts the server" phux --socket "$XDG_RUNTIME_DIR/phux/phux2.sock" ls
  updates unnamed-back.txt --rollback
  updates unnamed-update.txt
  kill "$(cat "$work/unnamed.pid")"
  wait
  phux server stop --yes >>"$out/unnamed.log" 2>&1
)
check "neither the app nor an update started one of 1.x" bash -c '! find "$1" -name phux.sock | grep .' _ "$work/unnamed"
check "and both are the new build" is "$new"
if [ "$channel" = blood ]; then
  # This phux follows next. The commit before its own stands there, as when next comes later.
  parent="$(OWN=$new LC_ALL=C perl -0777 -ne 'print $1 if /blood\n$ENV{OWN}\n([0-9a-f]{40})\n/' "$work/new/phux")"
  check "phux knows the commit before its own" test "${#parent}" -eq 40
  jq --arg sha "$parent" '.products.phux.sha = $sha | .products["phux-blood"].sha = $sha' "$root/packaging/release-manifest/next.json" >"$SERVED/next.json"
  minisign -S -s "$kit/key" -m "$SERVED/next.json" -x "$SERVED/next.json.minisig" </dev/null >/dev/null
  check "it does not go back to an older build on next" bash -c '! "$1" update' _ "$bin/phux"
  check "and leaves both as they are" is "$new"
  check "it follows next" grep -qx next "$bin/.phux-channel"
  if grep -q '^FAIL' "$results"; then exit 1; fi
  exit 0
fi
publish "$new"
updates taken-back.txt
check "phux update says when the channel has no app any more" grep -q 'has no Phux Blood now' "$out/taken-back.txt"
check "and leaves both as they are" is "$new"

# As docs/install-options.md says it.
rm -rf "${place:?}/${app:?}" "${place:?}/.phux-blood-previous"
[ "$mac" -eq 1 ] || rm -f "${place:?}/applications/sh.phux.blood.desktop"
check "nothing of it stays" bash -c '! find "$1" -maxdepth 2 -iname "*phux*blood*" | grep .' _ "$place"
[ -z "$rust" ] || check "the Rust app has every file as before" test "$(others)" = "$before"
check "the session goes on without it" goes_on
updates update-without.txt
check "phux update no longer speaks of it" bash -c '! grep -i "phux blood" "$1"' _ "$out/update-without.txt"
if grep -q '^FAIL' "$results"; then exit 1; fi
