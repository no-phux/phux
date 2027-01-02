#!/usr/bin/env bash
# Updates the phux and the desktop app that people have to those of a numbered release, before it is out, while a server
# runs. `phux update` must end well, and what runs in the server goes on. It asks the phux of before, so then the new
# one takes the server over by itself with `phux upgrade`. A release 1.x has no app, and its server goes on beside the
# one of 2.0, with what runs in it.
#
# usage: stable-update.sh DIST FROM     each holds phux-vX.Y.Z-TARGET, phux-desktop-vX.Y.Z-TARGET and, for a Mac,
#                                       phux-server-vX.Y.Z-TARGET. FROM is the release that is out.
#
# On a Mac the app is open meanwhile. It gets its name of now, and what led to it still does (renamed.sh). Then phux goes
# back to FROM, which has to find the app too.
#
# In a try DIST may have the version of FROM: then it is served as the one after it. UNSIGNED=true is for a try without
# Apple's certificate. Needs jq, minisign and perl.
set -euo pipefail
[ "$#" -eq 2 ] || { sed -n '8,9p' "$0" >&2; exit 2; }
# shellcheck source=packaging/blood-desktop/served.sh
source "$(dirname "$0")/served.sh"
dist="$(cd "$1" && pwd)" from="$(cd "$2" && pwd)"
mac=0 unsigned=0
[ "$(uname -s)" != Darwin ] || mac=1
[ "${UNSIGNED:-false}" != true ] || unsigned=1
# Short: a socket's path has a limit of about a hundred bytes.
work="$(mktemp -d /tmp/up.XXXXXX)" && work="$(cd "$work" && pwd -P)"
for name in $(env | sed -nE 's/^((PHUX|XDG)_[A-Z0-9_]*)=.*/\1/p'); do unset "$name"; done
bin="$work/home/.local/bin"
phux() { "$bin/phux" "$@"; }
pid=
trap '[ -z "${open_pid:-}" ] || kill "$open_pid" 2>/dev/null || true; phux server stop --yes >/dev/null 2>&1 || true; [ -z "$pid" ] || kill "$pid" 2>/dev/null || true; rm -rf "${work:?}"' EXIT
export SERVED="$work/served" HOME="$work/home" XDG_RUNTIME_DIR="$work/run" SHELL=/bin/sh
export PHUX_NO_SERVICE=1 PHUX_NO_UPDATE_CHECK=1 PHUX_NO_AUTO_LISTEN=1 PHUX_REQUIRE_SIGNATURE=1
mkdir -p "$SERVED" "$work/tools" "$HOME/.config/phux" "$work/apps"
mkdir -m 700 "$XDG_RUNTIME_DIR"
printf '[defaults]\nshell = "/bin/sh"\n' >"$HOME/.config/phux/config.toml"
serving_curl "$work/tools/curl"
export PATH="$work/tools:$PATH"
# New keys of minisign 2 are of a kind that phux does not read yet. -E asks for one of the old kind.
minisign -G -E -W -f -p "$work/key.pub" -s "$work/key" >/dev/null 2>&1 ||
  minisign -G -W -f -p "$work/key.pub" -s "$work/key" >/dev/null

old="$(version_in "$from")" new="$(version_in "$dist")"
kinds=(phux phux-desktop) with=(--app --applications-dir "$work/apps")
# That phux also knows no app whose certificate it could ask for.
[[ $old != [01].* ]] || kinds=(phux) with=() unsigned=0
[ "$mac" -eq 0 ] || kinds+=(phux-server)
as_next() { # KIND: of DIST, under the name of the next version
  local was="$1-v$old-$target" stem="$1-v$new-$target" within="$work/next/$1"
  mkdir -p "$within"
  tar -xzf "$dist/$was.tar.gz" -C "$within"
  mv "$within/$was" "$within/$stem"
  if [ "$1" = phux-desktop ]; then
    bash "$here/bundle.sh" name "v$new" "$within/$stem/$app/$build"
    [ "$mac" -eq 0 ] || codesign --force --deep --options runtime --sign - "$within/$stem/$app"
  fi
  COPYFILE_DISABLE=1 tar -czf "$SERVED/$stem.tar.gz" -C "$within" "$stem"
  echo "$(sum "$SERVED/$stem.tar.gz")  $stem.tar.gz" >"$SERVED/$stem.tar.gz.sha256"
}

for kind in "${kinds[@]}"; do cp "$from/$kind-v$old-$target.tar.gz" "$from/$kind-v$old-$target.tar.gz.sha256" "$SERVED/"; done
serve_stable "$old" "$work/key"
installer_with_key "$work/key.pub" "$work/install.sh"
# The app of before may be of a try too.
[ "$mac$unsigned" != 11 ] || without_certificate "$work/install.sh"
sh "$work/install.sh" ${with[@]+"${with[@]}"} --no-repo --no-modify-path --install-dir "$bin"
# An app up to 2.1.0 has its former name on a Mac.
was_app="$app" now_app="$app"
if [ "$mac" -eq 1 ]; then
  now_app=Phux.app
  ! LC_ALL=C grep -aqF .phux-older-app "$bin/phux" || was_app=Phux.app
fi
[ -z "${with[*]-}" ] || [ "$(cat "$work/apps/$was_app/$build")" = "v$old" ] || fail "the app is not $old"
takes_key "$bin/phux" "$(tail -n 1 "$work/key.pub")" "$unsigned"

until_ok() { # COMMAND...: it may take 20 seconds
  local tries=100
  until "$@"; do tries=$((tries - 1)); [ "$tries" -gt 0 ] || return 1; sleep 0.2; done
}
is_installed() { # NEW SAID: the program is that of NEW, and says so
  [ "$(phux --version)" = "phux $2" ] || fail "phux is $(phux --version)"
  [ "$(tar -xzOf "$SERVED/phux-v$1-$target.tar.gz" "phux-v$1-$target/phux" | cksum)" = "$(cksum <"$bin/phux")" ] || fail "phux is not that of $1"
}
echoed() { [ "$(phux snapshot proof | grep -cx "$1")" -eq 2 ]; }
server() { phux status --json | jq -er .pid; }
runs() { # the program of the server, as the system says it
  if [ "$mac" -eq 1 ]; then /usr/sbin/lsof -a -p "$pid" -d txt -Fn | sed -n 's/^n//p' | grep '/phux$' | head -1
  else readlink "/proc/$pid/exe"; fi
}
is_from() { # VERSION: the server runs the program of it
  if [ "$mac" -eq 1 ]; then [ "$(runs)" = "$HOME/Library/Application Support/sh.phux/Server/Versions/v$1/phux Server.app/Contents/MacOS/phux" ]
  else [ "$(runs)" = "$bin/phux" ]; fi
}
goes_on() { # WHEN WORD
  [ "$(server)" = "$pid" ] || fail "$1, it is another server"
  phux send-keys proof "$2" Enter
  until_ok echoed "$2" || fail "$1, what ran in the server does not answer: $(phux snapshot proof)"
}
ends_well() { # ARGUMENT...
  local said status=0
  said="$(phux "$@" 2>&1)" || status=$?
  echo "$said"
  [ "$status" -eq 0 ] || fail "phux $* ended with $status"
  # A phux 1.x asks its server all the same, and that one is to go on as it is.
  said="$(grep -v 'this build has no phux 1.x server. This is no fault' <<<"$said" || true)"
  if grep -iE 'went on with the old|refused|not updated|could not|nothing was lost' <<<"$said"; then fail "phux $* says that it did not work"; fi
}

# The phux of before still reaches its own server, wherever that one runs from.
if [[ $old == [01].* ]]; then
  cp "$bin/phux" "$work/was"
  was() { "$work/was" "$@"; }
  answers() { # WHEN WORD
    kill -0 "$pid" || fail "$1, the server of $old is gone"
    was send-keys proof "$2" Enter
    was_echoed() { [ "$(was snapshot proof | grep -cx "$1")" -eq 2 ]; }
    until_ok was_echoed "$2" || fail "$1, what ran in the server of $old does not answer: $(was snapshot proof)"
  }
  phux new --json -s proof -- /bin/cat >/dev/null
  pid="$(phux status --json | jq -er '.pid // .server.pid')"
  answers "before the update" before
  echo "ok    $old is installed, and its server runs"
  for kind in "${kinds[@]}"; do cp "$dist/$kind-v$new-$target.tar.gz" "$dist/$kind-v$new-$target.tar.gz.sha256" "$SERVED/"; done
  serve_stable "$new" "$work/key"
  ends_well update
  is_installed "$new" "$new"
  answers "after the update" updated
  echo "ok    phux update brought $new, and what runs in the server of $old goes on"
  phux new --json -s two -- /bin/cat >/dev/null
  phux ls | grep -q '^proof ' || fail "the session of $old did not come along: $(phux ls)"
  ends_well upgrade
  answers "after phux upgrade" upgraded
  echo "ok    $new has a server of its own, with the session of $old, and takes it over by itself"
  exit
fi

phux new --json -s proof -- /bin/cat >/dev/null
pid="$(server)"
is_from "$old" || fail "the server runs $(runs)"
goes_on "before the update" before
echo "ok    $old is installed, and its server runs $(runs)"
cp "$bin/phux" "$work/before"
if [ "$mac" -eq 1 ]; then
  # shellcheck source=packaging/blood-desktop/renamed.sh
  source "$here/renamed.sh"
  leads_to "$was_app"
fi

served=$new
if [ "$new" = "$old" ]; then
  new="${old%.*}.$((${old##*.} + 1))"
  echo "      both are $old: the later one is served as $new"
  for kind in "${kinds[@]}"; do as_next "$kind"; done
else
  for kind in "${kinds[@]}"; do cp "$dist/$kind-v$new-$target.tar.gz" "$dist/$kind-v$new-$target.tar.gz.sha256" "$SERVED/"; done
fi
serve_stable "$new" "$work/key"
ends_well update
is_installed "$new" "$served"
[ "$(cat "$work/apps/$now_app/$build")" = "v$new" ] || fail "the app is not $new: $(ls -A "$work/apps")"
"$work/apps/$now_app/$program" --version
[ "$mac" -eq 0 ] || still_leads_to "$now_app" "$was_app" "$new" "after the update"
until_ok is_from "$new" || fail "after the update the server runs $(runs)"
goes_on "after the update" updated
echo "ok    phux update brought $new and its app, and the server went on with it"

ends_well upgrade
until_ok is_from "$new" || fail "after phux upgrade the server runs $(runs)"
goes_on "after phux upgrade" upgraded
echo "ok    the new phux took the server over by itself"

# Each app is kept with the name of the phux that came with it. In a try that one calls itself by its own version still.
[ "$new" = "$served" ] || printf 'v%s' "$served" >"$work/apps/.phux-blood-previous/phux"
# The server may stay with the later build, which then says so with a 2.
phux update --rollback || [ "$?" -eq 2 ] || fail "phux update --rollback did not work"
cmp "$work/before" "$bin/phux" || fail "phux is not that of $old again"
[ "$(cat "$work/apps/$was_app/$build")" = "v$old" ] || fail "the app is not $old again: $(ls -A "$work/apps")"
phux update --check | tee "$work/check"
grep -q '^desktop:  .* is ready' "$work/check" || fail "the phux of $old does not find its app"
[ "$mac" -eq 0 ] || still_leads_to "$was_app" "$now_app" "$old" "after the way back"
echo "ok    phux went back to $old, and finds its app"
[ "${missed:-0}" -eq 0 ] || fail "$missed of what led to the app no longer does; see FAIL above"
