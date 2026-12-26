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
# that pane then. PHUX_TIMEOUT bounds each answer, since the hook has 5 s.
export PHUX_TIMEOUT="${PHUX_TIMEOUT:-2}"
status=$("$phux" status --json 2>/dev/null) || exit 0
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
    ! kill -0 "$pid" 2>/dev/null || return 0
    rm -f "$mark" 2>/dev/null || rmdir "$mark" 2>/dev/null
  done
  return 1
}

# Say that the pane has this agent. A person may have named it, or `phux agent
# start` did: that name stays. A guest leaves the pane's name alone.
name_pane() {
  [ -z "$guest" ] || return 0
  case $("$phux" agent show --json "$target" 2>/dev/null) in
    '' | *'"agent_record"'*'\"kind\":\"codex\"'*) return 0 ;;
    *'\"kind\":'*) ;;
    *'"agent_record"'*) return 0 ;;
  esac
  run_phux agent set "$target" --name codex --kind codex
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
    [ -n "$guest" ] || run_phux agent clear "$target"
    ;;
  *) exit 2 ;;
esac
exit 0
