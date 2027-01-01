#!/usr/bin/env bash
# Updates the phux and Phux Blood that people have to those of a numbered release, before it is out, while a server
# runs. `phux update` must end well, and what runs in the server goes on. It asks the phux of before, so then the new
# one takes the server over by itself with `phux upgrade`, and two ways lead back with everything running. A release 1.x
# has no app, and its server goes on beside the one of 2.0, with what runs in it.
#
# usage: stable-update.sh DIST FROM     each holds phux-vX.Y.Z-TARGET, phux-desktop-vX.Y.Z-TARGET and, for a Mac,
#                                       phux-server-vX.Y.Z-TARGET. FROM is the release that is out.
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
trap 'phux server stop --yes >/dev/null 2>&1 || true; [ -z "$pid" ] || kill "$pid" 2>/dev/null || true; rm -rf "${work:?}"' EXIT
export SERVED="$work/served" HOME="$work/home" XDG_RUNTIME_DIR="$work/run" SHELL=/bin/sh
# Until the switch no server in Blood starts in a home that is somebody's own. One among the temporary files is for a try,
# and so is this one in a try. Before a release phux has to take it for somebody's.
mkdir "$work/tmp"
if [ "$unsigned" -eq 1 ]; then export TMPDIR="$work"; else export TMPDIR="$work/tmp"; fi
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
# The first release in Blood says which phux in Rust leads back from it, and the tests tried that one. It is the one that
# is out now, and no later release can tell that any more. Of 1.x nothing leads back.
in_blood() { [ "$(tar -xzOf "$1/phux-v$2-$target.tar.gz" "phux-v$2-$target/phux" | LC_ALL=C grep -caF 'phux carries its own edge here:')" -gt 0 ]; }
if [[ $old != [01].* ]] && in_blood "$dist" "$new" && ! in_blood "$from" "$old"; then
  pin="$here/../../.config/released-phux.json"
  [ "$(jq -r .version "$pin")" = "$old" ] || fail "$old is out, and .config/released-phux.json has $(jq -r .version "$pin") as the last one in Rust"
  [ "$(jq -r --arg target "$target" '.archives[$target].archive' "$pin")" = "$(sum "$from/phux-v$old-$target.tar.gz")" ] ||
    fail ".config/released-phux.json has another archive of $old"
  echo "ok    $old is the last one in Rust, as .config/released-phux.json has it"
fi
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
[ -z "${with[*]-}" ] || [ "$(cat "$work/apps/$app/$build")" = "v$old" ] || fail "the app is not $old"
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
[ "$(cat "$work/apps/$app/$build")" = "v$new" ] || fail "the app is still $(cat "$work/apps/$app/$build")"
"$work/apps/$app/$program" --version
until_ok is_from "$new" || fail "after the update the server runs $(runs)"
goes_on "after the update" updated
echo "ok    phux update brought $new and its app, and the server went on with it"

ends_well upgrade
until_ok is_from "$new" || fail "after phux upgrade the server runs $(runs)"
goes_on "after phux upgrade" upgraded
echo "ok    the new phux took the server over by itself"

leads_back() { # ARGUMENT...: to the release of before, by these words
  ends_well "$@"
  [ "$(phux --version)" = "phux $old" ] || fail "after phux $* it is $(phux --version)"
  until_ok is_from "$old" || fail "after phux $* the server runs $(runs)"
  goes_on "after phux $*" "back$#"
  echo "ok    phux $* brought $old back, and the server went on with it"
}
leads_back update --rollback
# In a try of one version there is nothing to go back to by its number.
if [ "$served" != "$old" ]; then
  ends_well update
  until_ok is_from "$new" || fail "after another update the server runs $(runs)"
  goes_on "after another update" again
  takes_key "$bin/phux" "$(tail -n 1 "$work/key.pub")" "$unsigned"
  leads_back update --channel stable --version "v$old"
  takes_key "$bin/phux" "$(tail -n 1 "$work/key.pub")" "$unsigned"
fi

# The next day: no server runs, and the new phux starts one.
ends_well update
until_ok is_from "$new" || fail "after the last update the server runs $(runs)"
phux server stop --yes
phux new --json -s next -- /bin/cat >/dev/null || fail "$new takes over the server of $old, and starts none itself"
pid="$(server)"
is_from "$new" || fail "the server that $new started runs $(runs)"
echo "ok    $new also starts a server itself"
