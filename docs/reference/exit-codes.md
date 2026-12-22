# Exit codes

Exit statuses, for scripts. `phux help exit-codes` prints the same table.

<!--
GENERATED FILE - do not edit. A unit test byte-compares this page
against `phux gen-reference-docs` output and fails on any drift, so
hand edits do not survive. Regenerate with `just docs-gen`.
-->

Every exit code the `phux` binary uses, from the canonical in-code table that also renders `phux help exit-codes`. The codes are chosen so a script can branch: `3` is distinct from `1` because retry is right for `3` and wrong for `1`; `run`'s timeout is `125` rather than `124` because `run` mirrors the exit code of the command it ran, and the child itself may legitimately exit `124`.

| Code | Meaning |
|---|---|
| `0` | Success. |
| `1` | Failure: no server, no such target, or the verb itself failed. |
| `2` | Usage error, or the server refused the request. |
| `3` | Unanswerable: the selector was resolved against a partial view of the fleet (a federation satellite was unreachable). Retry once the link is back — unlike 1, the target may exist. |
| `4` | Unreachable: the server did not answer within PHUX_TIMEOUT (default 10s), or a remote host never answered the dial. Unlike 1, this is no answer: retry once the server responds. |
| `10` | Something to look at: `phux preview-upgrade`, which comes with phux 2.0, found things you should look at after the move. 0 is nothing to look at, 1 is that it couldn't tell. |
| `124` | A waiting verb (`wait`, `watch`, `resource wait`, `agent wait`, `agent start`, `agent prompt --wait`) gave up because `--timeout` expired. |
| `125` | `phux run` gave up because `--timeout` expired; otherwise `run` mirrors the exit code of the command it ran, so `phux run … && next` composes like a shell. |

`phux run` exits with the child command's own code on success, so `phux run … && next` composes like a shell. A `--help` or `--version` request exits `0`, including when the reader hangs up early (`phux --help | head`).
