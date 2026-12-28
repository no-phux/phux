---
publish: false
---

# Run it again

For a [creator](./creators.md) that phux may ask to
[start things](./creators.md#when-phux-starts-things).

What ended may be started again if its flavor has `"can_run_again": true`.
`review_start` comes first, with the `saved` options, and in `kept` what the
run before left with `block_keep`. Answer `start_review` with:

- `options`: what to start. phux starts exactly these, so put in how to go on;
- `summary`: `argv`, `directory` and `env_names`, for a person to read, and in
  `note` one line that they should know first. Everyone in the session may read
  the note, the folder and the names. The rest is for `whole`, which only the
  owner gets: a line for each thing, such as a whole address or
  `sets PATH=/work/bin`. Say there all that decides what runs;
- `needs_owner`: `true` when the owner has to say yes first. Say so for
  anything they would not want to run a second time without being asked.

You may be asked at any time, and nobody may start it after all. While you are
away it stays ended. What ended with a server is started again by the next one
once you have registered, however late, but not after an upgrade in between.
Nor if it `needs_owner`, or the person turned that off
([`restore.on-start`](./reference/config.md)).
