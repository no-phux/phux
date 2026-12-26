#!/bin/sh
# The plugin's lifecycle hook. One arm per registration in hooks/hooks.json.
# Codex's payload arrives on stdin and is read through `phux agent
# hook-payload`, which prints shell-safe tokens and never the prompt text,
# tool input, or tool output. Best effort and silent: every phux call is
# allowed to fail, and nothing is printed back to Codex.
set -u

[ "$#" -eq 1 ] || exit 2
[ "${PHUX_AGENT_REPORTING:-1}" != 0 ] || exit 0
[ -n "${PHUX_TERMINAL_ID:-}" ] || exit 0
# Every window of Codex shares one background server, unless that is turned
# off. It runs this with the environment of the window that started it, so
# nothing here says which pane it is about. Codex then tells the pane itself
# what it does, by its own escape sequences. Without `ps` nobody knows.
case $(ps -o args= -p "$PPID" 2>/dev/null) in
  '' | 'codex app-server '* | *'/codex app-server '*) exit 0 ;;
esac

phux=${PHUX_AGENT_PHUX_BIN:-phux}
target="@$PHUX_TERMINAL_ID"

run_phux() {
  "$phux" "$@" >/dev/null 2>&1 || true
}

# One answer says what the server is. It has a `pane_problem` when this
# process does not run in the pane its environment names: nothing here is about
# that pane then. PHUX_TIMEOUT bounds each answer, since the person
# waits for it.
#
# One that hangs is left alone for a minute by what comes with each prompt and
# tool, here and in the mail's hook. The others ask it again.
export PHUX_TIMEOUT="${PHUX_TIMEOUT:-1}"
hangs=${PLUGIN_DATA:+$PLUGIN_DATA/hangs}
case $1:$hangs in
  working:?* | tool-*:?*) [ -z "$(find "$hangs" ! -mmin +1 2>/dev/null)" ] || exit 0 ;;
esac
status=$("$phux" status --json 2>/dev/null)
case $?:$hangs in
  0:*) [ ! -e "$hangs" ] || rm -f "$hangs" ;;
  # It did not answer in time.
  4:?*) { mkdir -p "${hangs%/*}" && : > "$hangs"; } 2>/dev/null; exit 0 ;;
  *) exit 0 ;;
esac
case $status in
  *'"pane_problem": "'* | *'"pane_problem":"'*) exit 0 ;;
esac
# A phux of a protocol major above 2 gets no reports: a command could mean
# something else there. One that does not name its protocol is of major 1.
major=1
case $status in
  *'"client_protocol"'*'"major"'*)
    major=${status#*'"client_protocol"'}
    major=${major#*'"major"'}
    major=${major#*:}
    major=${major# }
    major=${major%%[!0-9]*}
    ;;
esac
# A 2.0 server keeps the sessions of agents, and a 1.x one that lists them.
case $major:$status in
  1:*'"resource_kinds"'* | 2:*) streams=yes ;;
  1:*) streams=no ;;
  *) exit 0 ;;
esac

# shellcheck disable=SC2046 # the helper prints tokens with no IFS or glob characters
set -- "$1" $("$phux" agent hook-payload 2>/dev/null)
session=${2:--}
tool=${4:--}
chars=${6:-0}
reason=${7:--}
source=${8:--}

# Which conversation this Codex has on the screen, and the session in the pane
# that is for it. Codex does not say when it leaves one for another, and another
# agent can have a session in the pane too, as a `codex exec` that this one runs
# does. So it is kept for each running Codex, which is what started this hook.
kept=
[ -z "${PLUGIN_DATA:-}" ] || kept="$PLUGIN_DATA/pane-$PHUX_TERMINAL_ID-$PPID"
on=
stream=
guest=
[ -z "$kept" ] || [ ! -s "$kept" ] || read -r on stream guest < "$kept"
case $1:$on in
  start:* | *:"$session") ;;
  # It went back to one that it had before.
  working:?*) [ "$session" = - ] || set -- back ;;
  # Word of one that it left. A question there waits for the person all the same.
  *:?*)
    [ "$1" != blocked ] || run_phux ask "$target" "Codex needs attention"
    exit 0
    ;;
esac
stream=${stream:-$target}

# Whether another of its kind was in the pane before this one, which it runs as a
# tool. Marks of those that were killed go.
is_guest() {
  [ -n "${PLUGIN_DATA:-}" ] || return 1
  for mark in "$PLUGIN_DATA/pane-$PHUX_TERMINAL_ID-"*; do
    [ -e "$mark" ] || continue
    pid=${mark##*"pane-$PHUX_TERMINAL_ID-"}
    pid=${pid%%[!0-9]*}
    [ "$pid" != "$PPID" ] || continue
    if kill -0 "$pid" 2>/dev/null; then
      # A guest that outlives its host makes nobody a guest.
      case $(cat "$mark" 2>/dev/null) in *" guest") continue ;; esac
      return 0
    fi
    rm -f "$mark" 2>/dev/null || rmdir "$mark" 2>/dev/null
  done
  return 1
}

# One text field of the pane's record, which `phux agent show` has as JSON in JSON.
field() {
  key="\\\"$1\\\":\\\""
  case $record in *"$key"*) ;; *) return 0 ;; esac
  value=${record#*"$key"}
  printf %s "${value%%'\"'*}"
}

# What the pane's record says. Fails if phux does not answer.
read_record() {
  name='' kind='' attention=''
  record=$("$phux" agent show --json "$target" 2>/dev/null) || return 1
  case $record in *'"agent_record"'*) ;; *) return 0 ;; esac
  record=${record#*'"agent_record"'}
  record=${record%%'}"'*}
  name=$(field name) kind=$(field kind) attention=$(field attention)
}

# A name that no integration gives is a person's. It stays when an agent
# comes, goes or runs another one, until the person takes it away.
is_persons() {
  case ${name##*-} in '' | *[!0-9]*) plain=$name ;; *) plain=${name%-*} ;; esac
  case $plain in
    '' | amp | claude | codex | cursor-agent | gemini | goose | grok | omp | opencode | pi | shell-agent) return 1 ;;
  esac
}

# Say of the pane's record that this agent (or with no kind: none) is there.
write_record() {
  set -- agent set "$target" --name "$name" ${1:+--kind "$1"} ${attention:+--attention "$attention"}
  run_phux "$@"
}

# Say that the pane has this agent. A guest leaves that to its host.
name_pane() {
  [ -z "$guest" ] && read_record && [ "$kind" != codex ] || return 0
  is_persons || { name=codex; attention=; }
  write_record codex
}

# It has left the pane.
leave_pane() {
  [ -z "$guest" ] && read_record || return 0
  if is_persons; then write_record ""; else run_phux agent clear "$target"; fi
}

# Say which conversation it has now.
begin() {
  [ -z "$on" ] || run_phux agent session close "$stream"
  stream=$("$phux" agent session open "$target" --provider codex --native-id="$session" 2>/dev/null) || stream=
  stream=${stream:-$target}
  [ -z "$kept" ] || { mkdir -p "$PLUGIN_DATA" && printf '%s %s %s\n' "$session" "$stream" "$guest" > "$kept"; } 2>/dev/null
  emit session_start
}

# Emit one record. An upgrade refuses records until the next server runs ("the
# server is upgrading"), so that refusal alone is resent for up to ~3s.
emit() {
  [ "$streams" = yes ] || return 0
  kind=$1
  shift
  tries=0
  while [ "$tries" -lt 10 ]; do
    err=$("$phux" agent emit "$stream" --type "$kind" "$@" 2>&1 >/dev/null </dev/null) && return 0
    case $err in *'server is upgrading'*) ;; *) return 0 ;; esac
    tries=$((tries + 1))
    sleep 0.3 2>/dev/null || return 0
  done
}

emit_tool() {
  if [ "$tool" = - ]; then
    emit "$1"
  else
    emit "$1" --data "{\"tool_name\":\"$tool\"}"
  fi
}

case "$1" in
  start)
    [ -n "$on" ] || ! is_guest || guest=guest
    name_pane
    if [ "$streams" = yes ] && [ "$session" != - ] && [ "$source" != compact ]; then
      begin
    fi
    ;;
  working | back)
    [ "$1" = working ] || [ "$streams" = no ] || begin
    emit prompt --data "{\"chars\":$chars}"
    ;;
  tool-start) emit_tool tool_start ;;
  tool-end) emit_tool tool_end ;;
  blocked)
    emit ask
    run_phux ask "$target" "Codex needs attention"
    ;;
  done)
    # Another kind of agent that was here for a while took the pane's name along.
    name_pane
    emit stop
    ;;
  clear)
    if [ "$reason" = - ]; then
      emit session_end
    else
      emit session_end --data "{\"reason\":\"$reason\"}"
    fi
    [ "$streams" = no ] || run_phux agent session close "$stream"
    [ -z "$kept" ] || rm -f "$kept"
    leave_pane
    ;;
  *) exit 2 ;;
esac
exit 0
