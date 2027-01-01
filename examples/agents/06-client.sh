#!/usr/bin/env bash
#
# 06 — a phux client: see an agent's question and answer it.
#
# The flow of docs/building.md against a throwaway server: a program in a pane
# asks with `phux ask --wait`, the client finds the question with
# `phux agent questions`, answers it with `phux agent answer`, and checks that
# the program got the answer.
#
#   bash examples/agents/06-client.sh
#
# $PHUX, else target/blood/phux (see lib.sh).

source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
phux_start_server

json() { python3 -c "import json,sys; d=json.load(sys.stdin); print($1)"; }

pane="$(phux snapshot --json "$PHUX_SESSION" | json '"@" + str(d["pane"])')"

section "a program in the pane asks, and waits for the answer"
phux send-keys "$pane" \
    'echo "got: $(phux ask --wait --id deploy-7 --suggest yes --suggest no . "Deploy to staging?")"' \
    Enter

section "phux agent questions: what is open"
id=""
for (( attempt=0; attempt<200; attempt++ )); do
    questions="$(phux agent questions "$pane")"
    id="$(printf '%s' "$questions" | json 'd["questions"][0]["id"] if d["questions"] else ""')"
    [[ -n "$id" ]] && break
    sleep 0.1
done
printf '%s\n' "$questions"

revision="$(printf '%s' "$questions" | json 'd["questions"][0]["revision"]')"

section "phux agent answer --id $id --revision $revision --choice 1"
phux agent answer --id "$id" --revision "$revision" --choice 1 --json "$pane"

phux wait --until "got: yes" --timeout 10 "$pane" >/dev/null
echo "the program received the answer"
