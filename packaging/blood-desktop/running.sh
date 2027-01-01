# shellcheck shell=bash
# For a proof that what runs in a server goes on. Sourced after served.sh; whoever does that sets bin, the folder of phux,
# and a HOME of its own.
mac=0 pid=
[ "$(uname -s)" != Darwin ] || mac=1
phux() { "${bin:?}/phux" "$@"; }
ends_all() {
  phux server stop --yes >/dev/null 2>&1 || true
  [ -z "$pid" ] || kill "$pid" 2>/dev/null || true
}

until_ok() { # COMMAND...: it may take 20 seconds
  local tries=100
  until "$@"; do tries=$((tries - 1)); [ "$tries" -gt 0 ] || return 1; sleep 0.2; done
}
echoed() { [ "$(phux snapshot proof | grep -cx "$1")" -eq 2 ]; }
server() { phux status --json | jq -er .pid; }
runs() { # the program of the server, as the system says it
  if [ "$mac" -eq 1 ]; then /usr/sbin/lsof -a -p "$pid" -d txt -Fn | sed -n 's/^n//p' | grep '/phux$' | head -1
  else readlink "/proc/$pid/exe"; fi
}
is_from() { # RELEASE: the server runs the program of it
  # A server in Blood has a second name for its file, and the system may say either.
  if [ "$mac" -eq 1 ]; then [ "$(runs)" -ef "$HOME/Library/Application Support/sh.phux/Server/Versions/$1/phux Server.app/Contents/MacOS/phux" ]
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

in_chat() { [ "$(phux chat read plan | grep -c "said $1")" -eq 1 ]; }
says() { # WORD: in the chat
  phux chat send plan -m "said $1" >/dev/null || fail "nothing can be said in the chat: $1"
  until_ok in_chat "$1" || fail "the chat lacks what was said: $(phux chat read plan)"
}
begins() { # A server with a session in which something runs, and a chat.
  phux new --json -s proof -- /bin/cat >/dev/null
  phux chat new plan >/dev/null
  says first
  pid="$(server)"
}
starts_twice() { # RELEASE WORD...: no server runs, and that phux starts one with all that was there, and again on what it wrote
  local release="$1" day before name word
  shift
  for day in one two; do
    before="$pid"
    phux server stop --yes
    phux server --ensure || fail "$release took a server over, and starts none itself"
    pid="$(server)"
    [ "$pid" != "$before" ] || fail "the server did not end"
    is_from "$release" || fail "the server that $release started runs $(runs)"
    for name in proof plan; do phux ls | grep -q "^$name " || fail "on day $day $name is gone: $(phux ls)"; done
    for word in "$@"; do until_ok in_chat "$word" || fail "on day $day the chat lacks \"$word\": $(phux chat read plan)"; done
    says "on day $day"
  done
  in_chat "on day one" || fail "what was said on day one is gone: $(phux chat read plan)"
}
