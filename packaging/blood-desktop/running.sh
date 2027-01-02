# shellcheck shell=bash
# For a proof that what runs in a server goes on. Sourced after served.sh; whoever does that sets bin, the folder of phux,
# and a HOME of its own. Another computer, `box`, is linked: a folder beside that HOME, reached by what stands in for ssh.
mac=0 pid='' stays=''
[ "$(uname -s)" != Darwin ] || mac=1
phux() { "${bin:?}/phux" "$@"; }
ends_all() {
  [ ! -x "$HOME.box/phux" ] || on_box server stop --yes >/dev/null 2>&1 || true
  phux server stop --yes >/dev/null 2>&1 || true
  [ -z "$pid" ] || kill "$pid" 2>/dev/null || true
  [ -z "$stays" ] || kill -9 "$stays" 2>/dev/null || true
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
  still_there "$1" "$2"
  on_box_goes_on "$1" "$2"
  waits "$1"
}
# A program that ignores the hangup. It says its number with each word, so another one in its place would show.
stays_pid() { stays="$(phux snapshot stays | sed -n 's/^stays \([0-9]*\)$/\1/p')"; [ -n "$stays" ]; }
is_gone() { ! kill -0 "$1" 2>/dev/null; }
it_heard() { phux snapshot stays | grep -qx "$stays heard $1"; }
still_there() { # WHEN WORD
  kill -0 "$stays" 2>/dev/null || fail "$1, process $stays, which ignores the hangup, is gone"
  phux send-keys stays "$2" Enter
  until_ok it_heard "$2" || fail "$1, process $stays is not in its pane: $(phux snapshot stays)"
  echo "ok    $1, process $stays, which ignores the hangup, is still in its pane"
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
on_box() { env -i HOME="$HOME.box" XDG_RUNTIME_DIR="$HOME.box/run" PATH="$HOME.box:$PATH" SHELL=/bin/sh PHUX_NO_SERVICE=1 PHUX_NO_AUTO_LISTEN=1 phux "$@"; }
links() { # It keeps the phux of the beginning.
  mkdir -p "$HOME.box/.config/phux"
  mkdir -m 700 "$HOME.box/run"
  cp "$bin/phux" "$HOME.box/phux"
  cp "$HOME/.config/phux/config.toml" "$HOME.box/.config/phux/"
  printf '\n[[satellites]]\nname = "box"\nendpoint = "ssh://box"\n' >>"$HOME/.config/phux/config.toml"
  {
    cat <<'SSH'
#!/bin/sh
while [ $# -gt 0 ] && [ "$1" != -- ]; do shift; done
[ $# -gt 2 ] || exit 0
shift 2
SSH
    printf 'exec env -i HOME="%s" XDG_RUNTIME_DIR="%s" PATH="%s" SHELL=/bin/sh PHUX_NO_SERVICE=1 PHUX_NO_AUTO_LISTEN=1 /bin/sh -c "$*"\n' \
      "$HOME.box" "$HOME.box/run" "$HOME.box:$PATH"
  } >"$HOME.box/ssh"
  chmod 700 "$HOME.box/ssh"
  export PHUX_SSH="$HOME.box/ssh"
  there="box/@$(on_box new --json -s there -- /bin/cat | jq -er .terminal_id)"
}
box_echoed() { [ "$(phux snapshot "$there" | grep -cx "$1")" -eq 2 ]; }
on_box_goes_on() { # WHEN WORD
  until_ok phux send-keys "$there" "$2" Enter || fail "$1, the linked computer is out of reach"
  until_ok box_echoed "$2" || fail "$1, what runs on the linked computer does not answer: $(phux snapshot "$there" 2>&1)"
}
waits() { # WHEN: the question is open
  phux agent questions proof | jq -e '.questions[0] | .id == "deploy" and .question == "Go on?"' >/dev/null ||
    fail "$1, the question is gone: $(phux agent questions proof)"
}
begins() { # A server with a session in which something runs, a chat, a question and a linked computer.
  links
  phux new --json -s proof -- /bin/cat >/dev/null
  # shellcheck disable=SC2016 # Its own shell reads that.
  phux new --json -s stays -- /bin/sh -c \
    'trap "" HUP; echo "stays $$"; while :; do if read -r word; then echo "$$ heard $word"; else sleep 1; fi; done' >/dev/null
  until_ok stays_pid || fail "the program that ignores the hangup does not start"
  phux chat new plan >/dev/null
  phux ask --json --id deploy --suggest yes proof "Go on?" >/dev/null
  says first
  pid="$(server)"
}
starts_twice() { # RELEASE WORD...: no server runs, and that phux starts one with all that was there, and again on what it wrote
  local release="$1" day before name word
  shift
  # A question ends with the program that asked it.
  phux agent answer --id deploy --text yes proof >/dev/null || fail "the question can't be answered"
  [ "$(phux ask --result deploy proof)" = yes ] || fail "who asked does not get the answer"
  for day in one two; do
    before="$pid"
    phux server stop --yes
    [ "$day" = two ] || until_ok is_gone "$stays" || fail "process $stays is left of a server that was stopped"
    phux server --ensure || fail "$release took a server over, and starts none itself"
    pid="$(server)"
    [ "$pid" != "$before" ] || fail "the server did not end"
    is_from "$release" || fail "the server that $release started runs $(runs)"
    for name in proof plan; do phux ls | grep -q "^$name " || fail "on day $day $name is gone: $(phux ls)"; done
    for word in "$@"; do until_ok in_chat "$word" || fail "on day $day the chat lacks \"$word\": $(phux chat read plan)"; done
    says "on day $day"
    on_box_goes_on "on day $day" "day-$day"
  done
  in_chat "on day one" || fail "what was said on day one is gone: $(phux chat read plan)"
}
