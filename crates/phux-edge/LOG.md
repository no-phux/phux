# The process that keeps the log

The [audit log](../../docs/security.md#audit-log) is a chain that one writer signs, and holds its folder locked while it
runs. That writer is a process of its own, `phux-edge --log DIR`. `phuxd` starts it. It listens nowhere, dials nobody,
and hears only `phuxd`, though nothing would hold it back from a network. `DIR` is the folder that has `audit.jsonl`.
So the key is not in the process that strangers talk to. This is no wall against somebody who already runs programs as the same user: they can read the key's file.

It has one socket, as descriptor 0, with a JSON object in each line, 128 KiB at most.

| `phuxd` says | Then |
| --- | --- |
| `{"reads": "summary"}` | First of all, and when the setting changes: how the owner's reads are kept. |
| `{"record": {"n": 12, "at": MS, "client": "laptop", "folds": true, "entry": {…}}}` | It is signed and written. `n` rises with each line, also over an upgrade. `at` is when it was seen. Where `folds` is true and it is a read of the owner's, it is only counted, with the others of that `client`, and a summary is written for each minute. |
| `{"missing": {"n": 13, "count": 40, "from": MS, "to": MS}}` | `phuxd` had no room for so many. The log says so, as a summary with the action `missing`. |
| `{"ends": true}` | It writes what is only counted, lets go of the folder, and ends. It does the same when `phuxd` is gone. |

| It says | That means |
| --- | --- |
| `{"log": BUILD}` | Its first line. |
| `{"wrote": 60, "counted": [58, 60], "settled": true}` | Nothing up to 60 is needed again: it is written, or it was no good and that is written. But `counted` are only counted so far, so `phuxd` keeps those. `settled` says that all which were `counted` in the words before this one are written now. |
| `{"failed": "…"}` | It can't write, and ends. It has said `wrote` for what it did write. `phuxd` starts the next one after a pause that grows, and says again what was not written. |

- Whoever did something hears of it once `wrote` has its line, so it is in the file before the answer. Nothing else waits:
  not other clients, not what a terminal shows, not what is only counted. After 1.5 seconds without a further `wrote`, or
  once it `failed`, the answers go out all the same, as does everything until the next `wrote`. What was asked for is done
  in any case.
- It is told of a call before the program that carries the call out, so the line is written also if `phuxd` dies then.
- A server without a log goes on. `phuxd` keeps lines until they are written, as many as it has room for, and
  `phux doctor` says when there are gaps.
- A line that can't be read is left out, and so is one whose number is not above the last one. How many that were is in
  a summary with the action `unread` or `old`, before the log says `wrote` for any of them.
- The number of a line that can't be read counts only when it is the next one.
- When the log dies between writing and saying so, a line can be there twice. A record has no place for `n`, and its
  format does not change for this.
- Two processes see things, so times can go back a little from one record to the next. The chain goes by the number.
