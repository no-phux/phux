#!/bin/sh
# The plugin's lifecycle hook. One arm per registration in hooks/hooks.json.
# Grok's payload arrives on stdin and is read through `phux agent
# hook-payload`, which prints shell-safe tokens and never the prompt text,
# tool input, or tool output. Conversation text reaches phux only on stdin:
# the transcript entry `phux agent hook-transcript` prints (ADR-0156), and the
# raw payload under `PHUX_AGENT_EMIT_RAW=1`. Best effort and silent: every phux call is
# allowed to fail, and nothing is printed back to Grok. Mail has its own hook,
# `phux-mail.sh`.
set -u

[ "$#" -eq 1 ] || exit 2
[ "${PHUX_AGENT_REPORTING:-1}" != 0 ] || exit 0
[ -n "${PHUX_TERMINAL_ID:-}" ] || exit 0

phux=${PHUX_AGENT_PHUX_BIN:-phux}
target="@$PHUX_TERMINAL_ID"
export PHUX_AGENT_KIND=grok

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

# Does the server serve AgentSession resources? `phux status --json` lists
# `resource_kinds` under `features` when it does. Probed once per hook. The
# same answer has a `pane_problem` when this process does not run in the pane
# its environment names, as one that was detached from it does not: nothing
# here is about that pane then. PHUX_TIMEOUT bounds each answer, since
# the hook has 5 s and the person waits for it.
#
# One that hangs is left alone for a minute by what comes with each prompt and
# tool, here and in the mail's hook. The others ask it again.
export PHUX_TIMEOUT="${PHUX_TIMEOUT:-1}"
hangs=${GROK_PLUGIN_DATA:+$GROK_PLUGIN_DATA/hangs}
case $1:$hangs in
  working:?* | tool-*:?*) [ -z "$(find "$hangs" ! -mmin +1 2>/dev/null)" ] || exit 0 ;;
esac
streams=no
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
# something else there. One that does not name its protocol is not refused.
major=
case $status in
  *'"client_protocol"'*'"major"'*)
    major=${status#*'"client_protocol"'}
    major=${major#*'"major"'}
    major=${major#*:}
    major=${major# }
    major=${major%%[!0-9]*}
    ;;
esac
if [ "${major:-1}" != 1 ] && [ "$major" != 2 ]; then
  exit 0
fi
case $status in
  *'"resource_kinds"'*) streams=yes ;;
esac
# A 2.0 server lists no features: every one keeps the sessions of agents.
[ "${major:-1}" != 2 ] || streams=yes

# Payload fields as `phux agent hook-payload` prints them: one line of
# shell-safe tokens, `-` when absent. A phux without the helper leaves
# every field absent, and the arms below still do their every-server work.
hook_session=-
hook_event=-
hook_tool=-
hook_kind=-
hook_chars=0
hook_reason=-
hook_source=-
payload=
entry=
turn=
# The payload copy, a transcript entry and its turn are given up however the
# hook leaves, including Grok killing it at its timeout.
trap 'rm -f ${payload:+"$payload"} ${entry:+"$entry"}; [ -z "$turn" ] || rmdir "$turn" 2>/dev/null' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
trap 'exit 129' HUP
if [ ! -t 0 ] && payload=$(mktemp 2>/dev/null); then
  cat > "$payload" 2>/dev/null || :
  fields=$("$phux" agent hook-payload < "$payload" 2>/dev/null) || fields=
  # shellcheck disable=SC2086 # the helper prints tokens with no IFS or glob characters
  set -- "$1" $fields
  if [ "$#" -eq 8 ]; then
    hook_session=$2
    hook_event=$3
    hook_tool=$4
    hook_kind=$5
    hook_chars=$6
    hook_reason=$7
    hook_source=$8
    case "$hook_chars" in *[!0-9]*) hook_chars=0 ;; esac
  fi
  set -- "$1"
fi

# Which conversation this Grok has on the screen, and the session in the pane
# that is for it. Grok does not say when it leaves one for another, and another
# agent can have a session in the pane too, as a `grok -p` that this one runs
# does. So it is kept for each running Grok, which is what started this hook.
kept=
[ -z "${GROK_PLUGIN_DATA:-}" ] || kept="$GROK_PLUGIN_DATA/pane-$PHUX_TERMINAL_ID-$PPID"
# Grok runs the hooks for a new conversation and for its first prompt at once:
# they take turns, and the first opens the session. None waits longer than 2 s,
# and a turn that a killed hook left is taken away once it is old.
case $1:$kept in
  start:?* | working:?*)
    mkdir -p "$GROK_PLUGIN_DATA" 2>/dev/null
    tries=0
    until mkdir "$kept.turn" 2>/dev/null && turn=$kept.turn; do
      tries=$((tries + 1))
      [ "$tries" -lt 20 ] && sleep 0.1 2>/dev/null && continue
      [ -z "$(find "$kept.turn" -prune -mmin +1 2>/dev/null)" ] || rmdir "$kept.turn" 2>/dev/null
      break
    done
    ;;
esac
on=
stream=
[ -z "$kept" ] || [ ! -s "$kept" ] || read -r on stream < "$kept"
case $1:$on in
  start:* | *:"$hook_session") ;;
  # It went back to one that it had before, or this hook came first.
  working:*) [ -z "$kept" ] || [ "$hook_session" = - ] || set -- back ;;
  # Word of one that it left. A question there waits for the person all the same.
  *:?*)
    [ "$1" != blocked ] || ask_for_dialog "Grok needs attention"
    exit 0
    ;;
esac
stream=${stream:-$target}

# What one that was killed here kept goes.
forget_killed() {
  [ -n "${GROK_PLUGIN_DATA:-}" ] || return 0
  for mark in "$GROK_PLUGIN_DATA/pane-$PHUX_TERMINAL_ID-"*; do
    [ -e "$mark" ] || continue
    pid=${mark##*"pane-$PHUX_TERMINAL_ID-"}
    pid=${pid%%[!0-9]*}
    kill -0 "$pid" 2>/dev/null || rm -f "$mark" 2>/dev/null || rmdir "$mark" 2>/dev/null
  done
}

# A 2.0 server keeps a name that a person gave the pane. That a hook names it, it
# knows by a name that is the kind; that one clears it, by PHUX_AGENT_KIND.
name_pane() {
  run_phux agent set "$target" --name grok --kind grok
}

# Say which conversation it has now.
begin() {
  [ -z "$on" ] || run_phux agent session close "$stream"
  stream=$("$phux" agent session open "$target" --provider grok --native-id="$hook_session" 2>/dev/null) || stream=
  stream=${stream:-$target}
  [ -z "$kept" ] || printf '%s %s\n' "$hook_session" "$stream" 2>/dev/null > "$kept"
  emit session_start
}

# One `agent emit`, its stdin from file $1 (empty: none). A graceful upgrade
# refuses appends from its cut of the stream until the re-exec ("the server
# is upgrading"), with nothing appended, so that refusal alone is resent for
# up to ~3s; every other failure stays best effort and silent.
emit_once() {
  input=${1:-/dev/null}
  shift
  tries=0
  while :; do
    err=$("$phux" agent emit "$stream" "$@" < "$input" 2>&1 >/dev/null) && return 0
    case $err in *'server is upgrading'*) ;; *) return 0 ;; esac
    tries=$((tries + 1))
    [ "$tries" -lt 10 ] || return 0
    sleep 0.3 2>/dev/null || return 0
  done
}

emit() {
  [ "$streams" = yes ] || return 0
  if [ "$#" -gt 1 ]; then
    emit_once "" --type "$1" --data "$2"
  else
    emit_once "" --type "$1"
  fi
}

emit_tool() {
  if [ "$hook_tool" != - ]; then
    emit "$1" "{\"tool_name\":\"$hook_tool\"}"
  else
    emit "$1"
  fi
}

# The whole payload, only when opted in, and never after `session_end`.
emit_raw() {
  if [ "${PHUX_AGENT_EMIT_RAW:-0}" = 1 ] && [ -n "$payload" ] && [ -s "$payload" ]; then
    [ "$streams" = yes ] || return 0
    emit_once "$payload" --type provider_raw --data -
  fi
}

# The transcript entry for this hook (ADR-0156): the prompt, a finished tool
# call, or the turn's last reply, as `phux.transcript/v1` data fed on stdin.
# On by default; `PHUX_AGENT_TRANSCRIPT=0` opts out. A phux without the
# helper prints nothing, and nothing is emitted.
emit_transcript() {
  [ "${PHUX_AGENT_TRANSCRIPT:-1}" != 0 ] || return 0
  [ "$streams" = yes ] || return 0
  [ -n "$payload" ] || return 0
  [ -s "$payload" ] || return 0
  entry=$(mktemp 2>/dev/null) || return 0
  # Older helpers ignore the hint and still emit the entry.
  if PHUX_AGENT_KIND=grok "$phux" agent hook-transcript < "$payload" > "$entry" 2>/dev/null && [ -s "$entry" ]; then
    emit_once "$entry" --type provider_raw --data -
  fi
  rm -f "$entry"
  entry=
}

case "$1" in
  start)
    forget_killed
    name_pane
    if [ "$streams" = yes ] && [ "$hook_session" != - ] && [ "$hook_session" != "$on" ] && [ "$hook_source" != compact ]; then
      begin
    fi
    emit_raw
    ;;
  working | back)
    [ "$1" = working ] || [ "$streams" = no ] || begin
    emit prompt "{\"chars\":$hook_chars}"
    emit_transcript
    emit_raw
    ;;
  tool-start)
    emit_tool tool_start
    emit_raw
    ;;
  tool-end)
    if [ "$hook_event" = PostToolUseFailure ] && [ "$hook_tool" != - ]; then
      emit tool_end "{\"tool_name\":\"$hook_tool\",\"ok\":false}"
    else
      emit_tool tool_end
    fi
    emit_transcript
    emit_raw
    ;;
  blocked)
    if [ "$hook_event" = Notification ]; then
      case "$hook_kind" in
        permission_prompt) kind=permission ;;
        elicitation_dialog|elicitation_url_dialog) kind=elicitation ;;
        idle_prompt) kind=idle ;;
        *) kind=$hook_kind ;;
      esac
      emit notification "{\"kind\":\"$kind\"}"
    else
      emit ask
    fi
    emit_raw
    ask_for_dialog "Grok needs attention"
    ;;
  done)
    # Another one that was here for a while took the name along. On a 1.x server
    # this would take a name away that a person gave.
    [ "$major" != 2 ] || name_pane
    emit_transcript
    emit stop
    emit_raw
    ;;
  clear)
    emit_raw
    if [ "$hook_reason" != - ]; then
      emit session_end "{\"reason\":\"$hook_reason\"}"
    else
      emit session_end
    fi
    [ "$streams" = yes ] && run_phux agent session close "$stream"
    [ -z "$kept" ] || rm -f "$kept"
    run_phux agent clear "$target"
    ;;
  *)
    exit 2
    ;;
esac
exit 0
