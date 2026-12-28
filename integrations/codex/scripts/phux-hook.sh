#!/bin/sh
# The plugin's lifecycle hook. One arm per registration in hooks/hooks.json.
# Codex's payload arrives on stdin and is read through `phux agent
# hook-payload`, which prints shell-safe tokens and never the prompt text,
# tool input, or tool output. Conversation text reaches phux only on stdin: the
# entry `phux agent hook-transcript` prints (ADR-0156), which
# PHUX_AGENT_TRANSCRIPT=0 turns off. Best effort and silent: every phux call is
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
export PHUX_AGENT_KIND=codex

run_phux() {
  "$phux" "$@" >/dev/null 2>&1 || true
}

# The agent shows a dialog and reads the keys that answer it. A phux before
# --for-program ends with 2 and types an answer anyway. One that does not see
# the agent in the pane refuses: a person hears of it all the same.
ask_for_dialog() {
  "$phux" ask --for-program "$target" "$1" >/dev/null 2>&1 && return
  case $? in
    2) run_phux ask "$target" "$1" ;;
    4) ;; # It hangs, and would do so again.
    *) run_phux notify --pane "$target" "$1" ;;
  esac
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

# Two helpers read the payload. The copy goes however the hook leaves, including
# Codex killing it at its timeout.
payload=
trap 'rm -f ${payload:+"$payload"}' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
trap 'exit 129' HUP
payload=$(mktemp 2>/dev/null) || payload=
[ -z "$payload" ] || cat > "$payload" 2>/dev/null || :
# shellcheck disable=SC2046 # the helper prints tokens with no IFS or glob characters
set -- "$1" $("$phux" agent hook-payload < "${payload:-/dev/null}" 2>/dev/null)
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
[ -z "$kept" ] || [ ! -s "$kept" ] || read -r on stream < "$kept"
case $1:$on in
  start:* | *:"$session") ;;
  # It went back to one that it had before.
  working:?*) [ "$session" = - ] || set -- back ;;
  # Word of one that it left. A question there waits for the person all the same.
  *:?*)
    [ "$1" != blocked ] || ask_for_dialog "Codex needs attention"
    exit 0
    ;;
esac
stream=${stream:-$target}

# What one that was killed here kept goes.
forget_killed() {
  [ -n "${PLUGIN_DATA:-}" ] || return 0
  for mark in "$PLUGIN_DATA/pane-$PHUX_TERMINAL_ID-"*; do
    [ -e "$mark" ] || continue
    pid=${mark##*"pane-$PHUX_TERMINAL_ID-"}
    pid=${pid%%[!0-9]*}
    kill -0 "$pid" 2>/dev/null || rm -f "$mark" 2>/dev/null || rmdir "$mark" 2>/dev/null
  done
}

# A 2.0 server keeps a name that a person gave the pane. That a hook names it, it
# knows by a name that is the kind; that one clears it, by PHUX_AGENT_KIND.
name_pane() {
  run_phux agent set "$target" --name codex --kind codex
}

# Say which conversation it has now.
begin() {
  [ -z "$on" ] || run_phux agent session close "$stream"
  stream=$("$phux" agent session open "$target" --provider codex --native-id="$session" 2>/dev/null) || stream=
  stream=${stream:-$target}
  [ -z "$kept" ] || { mkdir -p "$PLUGIN_DATA" && printf '%s %s\n' "$session" "$stream" > "$kept"; } 2>/dev/null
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

# The prompt, a finished tool call or the last reply of the turn, for whoever
# reads the conversation. Its text is never on a command line.
emit_transcript() {
  [ "$streams" = yes ] && [ "${PHUX_AGENT_TRANSCRIPT:-1}" != 0 ] && [ -s "$payload" ] || return 0
  entry=$("$phux" agent hook-transcript < "$payload" 2>/dev/null)
  [ -z "$entry" ] || printf '%s\n' "$entry" | run_phux agent emit "$stream" --type provider_raw --data -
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
    forget_killed
    name_pane
    if [ "$streams" = yes ] && [ "$session" != - ] && [ "$source" != compact ]; then
      begin
    fi
    ;;
  working | back)
    [ "$1" = working ] || [ "$streams" = no ] || begin
    emit prompt --data "{\"chars\":$chars}"
    emit_transcript
    ;;
  tool-start) emit_tool tool_start ;;
  tool-end)
    emit_tool tool_end
    emit_transcript
    ;;
  blocked)
    emit ask
    ask_for_dialog "Codex needs attention"
    ;;
  done)
    # Another one that was here for a while took the name along. On a 1.x server
    # this would take a name away that a person gave.
    [ "$major" != 2 ] || name_pane
    emit_transcript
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
    run_phux agent clear "$target"
    ;;
  *) exit 2 ;;
esac
exit 0
