#!/usr/bin/env bash
# Stands in for an agent: it says who it is, writes its conversation down as the integrations do, and answers each line.
set -eu
n=0
entry() { phux agent emit --type provider_raw --data "{\"provider\":\"helper\",\"schema\":\"phux.transcript/v1\",\"entry\":$1}" .; }
says() { n=$((n + 1)); entry "{\"id\":\"e$n\",\"role\":\"$1\",\"text\":\"$2\",\"truncated\":false,\"final\":true}"; }
tool() { n=$((n + 1)); entry "{\"id\":\"e$n\",\"role\":\"tool\",\"text\":\"\",\"truncated\":false,\"final\":true,\"tool\":{\"name\":\"$1\",\"call_id\":\"e$n\",\"summary\":\"$2\",\"status\":\"$3\",\"output\":\"\"}}"; }
printf "\033]7501;state=idle:app=helper\033\\\\"
phux agent session open --provider helper . > /dev/null
says user 'The tests of the parser fail since this morning. Find out why and mend it, please.'
tool Read src/parser.rs ok
tool Grep 'fn next_token' ok
tool Bash 'cargo test -p parser' error
says assistant 'The lexer drops the **last token** when a line ends without a newline:\n\n```rust\nif self.at + 1 >= self.text.len() {\n    return None;\n}\n```\n\n1. The check is one off, so it goes to `self.at >= self.text.len()`.\n2. A test now has a line without an end.\n\nMore in [the notes](https://example.com/notes).'
says user 'ship it'
tool Edit src/parser.rs ok
tool Bash 'cargo test -p parser' ok
says assistant '| Suite | Before | Now |\n|---|---|---|\n| parser | 3 failed | 41 passed |\n\nAll is **green**.'
echo helper is ready
while IFS= read -r line; do
    line="$(printf %s "$line" | tr -d '\000-\037"\\' | sed 's/\[20[01]~//g')"
    says user "$line"
    if [ "$line" = ask ]; then
        answer="$(phux ask --wait --id push --suggest Push --suggest 'Not yet' . 'All tests pass. Shall I push this to the main branch?')"
        says assistant "You said $answer."
    else
        says assistant "Heard: $line."
    fi
done
