---
publish: false
---

# Write a creator

Show things from your own program as blocks in phux: conversations, jobs,
boards.

On phux 2.0, run your program with:

```sh
phux creator run -- ./your-program
```

Its standard input and output go to the server, its errors to you. If the
server goes away, its input ends. When the server is back, it is started again
and sends its proof, as [below](#come-back). When the server lets it go, or on
Ctrl-C and TERM, both end. What it starts does not count as
[you](./which-pane.md#what-only-you-may-do).

Keep the proof. Without it your blocks don't come back, and another program
of yours can take the name.

You send and read **one JSON object a line**, in UTF-8. `type` names the
message.

[What to remember](#what-to-remember) · [Every message](#every-message) ·
[Rules](#rules) · [Mistakes](#mistakes-we-have-seen)

## A whole conversation

`acme.rooms` is a chat service with one room, older than phux.

### Register

Say what you offer. Leave `proof` out the first time.

**You send**

```json
{
  "type": "creator_register",
  "declaration": {
    "name": "acme.rooms",
    "version": "1.0.0",
    "contract": 1,
    "flavors": [
      {
        "name": "room",
        "title": "Room",
        "opens": false,
        "options_format": "acme.none/1",
        "outputs": [
          {
            "name": "events",
            "delivery": "log",
            "formats": ["text/plain"],
            "watch": { "verbs": ["observe"] }
          }
        ],
        "methods": [
          {
            "name": "phux.tell/1",
            "effect": "write",
            "need": { "verbs": ["input"] },
            "repeat": "once",
            "timeout_ms": 30000
          }
        ],
        "facts": {
          "placeable": true,
          "needs_binding": false,
          "can_be_bound_to": false,
          "can_run_again": false,
          "controllable": false,
          "ends_with": "itself",
          "holds_server": false,
          "converses": true
        }
      }
    ]
  }
}
```

- `opens: false`: rooms begin in your service, and you announce them. With
  `true`, phux may also ask you to start one ([below](#when-phux-starts-things)).
- `controllable`: true only if something can be typed into it, or a method
  has `"drives": true`.
- A method whose argument is another block's key declares
  `"names": {"arg": "block", "need": {"verbs": ["input"]}}`. phux checks that
  right there. Take the block from the call's `names`, not from `args`.
- `"on_session": true` asks for a method's `need` on the block's session.
- `converses`: true if it can be told things or asks questions. What is
  `controllable` or `needs_binding` may ask without it.
- `ends_with`: `itself` if it lives elsewhere and goes on without phux.
  `creator` if you run it: **a server that stops sends `block_stop`**. An
  upgrade or a crash says nothing: keep the run, but end it if no server is
  back within 30 seconds.

**phux sends**

```json
{
  "type": "creator_ready",
  "generation": 1,
  "proof": "Y3JlYXRvcnMAAAAAAAAABGNyZWF0b3JzAAAAAAAAAAU=",
  "host": "mnzgkylun5zhgaaaaaaaaaaaae",
  "server": "mnzgkylun5zhgaaaaaaaaaaaam",
  "limits": {
    "line": 8388608,
    "record": 65536,
    "snapshot": 4194304,
    "event": 65536,
    "asks": 32,
    "blocks": 4096,
    "credit": 16777216
  },
  "runs": []
}
```

**Save `proof` now, before you send anything else.** It is a password: it
gives whoever has it everything you have in phux. Keep it in a file only its
owner can read (mode 0600), never log it, and never copy it to a second
installation.

`generation` goes into every message you send on this connection.

### Announce what you have

`external` is your own id for it. The same id is always the same block. phux
keeps it for good, so it must say nothing: never a title, a path or a name.

**You send**

```json
{
  "type": "block_announce",
  "generation": 1,
  "announce": {
    "external": "r-81",
    "flavor": "room",
    "name": "Release plan",
    "acts_for": "shared",
    "started_by": {
      "party": {
        "outside": { "creator": "acme.rooms", "id": "u-7", "kind": "person" }
      },
      "label": "Alice"
    },
    "status": { "activity": "idle" }
  }
}
{ "type": "list_done", "generation": 1 }
```

`list_done` says that this is everything. phux starts nothing before it.

**phux sends**

```json
{
  "type": "block_announced",
  "external": "r-81",
  "answer": {
    "ok": {
      "new": {
        "block": {
          "host": "mnzgkylun5zhgaaaaaaaaaaaae",
          "block": "mnzgkylun5zhgaaaaaaaaaaaay"
        },
        "run": 1
      }
    }
  }
}
```

From now on `block`, `run` and `generation` together say what you mean.

### Say what happens

Bodies are base64. This one is `Shall we ship on Friday?`.

**You send**

```json
{
  "type": "block_output",
  "block": "mnzgkylun5zhgaaaaaaaaaaaay",
  "run": 1,
  "generation": 1,
  "output": "events",
  "item": {
    "record": {
      "kind": "said",
      "source_seq": 1,
      "by": {
        "party": {
          "outside": { "creator": "acme.rooms", "id": "u-9", "kind": "person" }
        },
        "label": "Bob"
      },
      "body": "U2hhbGwgd2Ugc2hpcCBvbiBGcmlkYXk/"
    }
  }
}
{
  "type": "block_status",
  "block": "mnzgkylun5zhgaaaaaaaaaaaay",
  "run": 1,
  "generation": 1,
  "activity": "working",
  "note": "Bob asked something"
}
```

**`source_seq` starts at 1** and goes up by one for each record. phux ignores a
number it has, so send a record again if in doubt. Never use a time for it.

Keep something back with `"withheld": true` and an empty body.

### Someone in phux says something

**phux sends**

```json
{
  "type": "block_call",
  "request": 2,
  "of": { "block": "mnzgkylun5zhgaaaaaaaaaaaay", "run": 1, "generation": 1 },
  "call": {
    "method": "phux.tell/1",
    "args": {
      "format": "phux.tell/1",
      "bytes": "eyJ0ZXh0IjoiSWYgdGhlIHRlc3RzIHBhc3MuIiwid2hlbl9idXN5IjoicXVldWUifQ=="
    },
    "from": {
      "party": { "principal": "owner" },
      "evidence": "issued",
      "label": null
    },
    "operation": "mnzgkylun5zhgaaaaaaaaaaabq",
    "within_ms": 30000
  }
}
```

`args` is `{"text":"If the tests pass.","when_busy":"queue"}`.

**Check `from` on your side, every time.** phux let this caller through; that
says nothing about who may write in this room. Only `"evidence": "issued"` is
something phux checked itself.

**You send**

```json
{
  "type": "block_output",
  "block": "mnzgkylun5zhgaaaaaaaaaaaay",
  "run": 1,
  "generation": 1,
  "output": "events",
  "item": {
    "record": {
      "kind": "said",
      "source_seq": 2,
      "by": {
        "party": {
          "outside": { "creator": "acme.rooms", "id": "u-7", "kind": "person" }
        },
        "label": "Alice"
      },
      "body": "SWYgdGhlIHRlc3RzIHBhc3Mu"
    }
  }
}
{
  "type": "block_result",
  "request": 2,
  "answer": {
    "ok": { "format": "phux.told/1", "bytes": "ImFjY2VwdGVkIg==" }
  }
}
```

The result is `"accepted"`, `"queued"` or `"typed"`, as JSON in base64.

There is **one way to refuse**, for a `tell` and for every other call. Answer
with `failed` instead of `ok`, and choose honestly:

| `answer` | You promise |
| --- | --- |
| `{"failed":{"refused":{"why":"…"}}}` | Nothing happened |
| `{"failed":{"failed":{"why":"…"}}}` | You tried, and it did not work |
| `{"failed":{"unknown":{"why":"…"}}}` | You can't tell |

phux may send the same `operation` again when it did not hear you. Do it once,
and give the first answer again. **Remember finished operations for 24 hours.**

### Ask something

**You send**

```json
{
  "type": "block_ask",
  "block": "mnzgkylun5zhgaaaaaaaaaaaay",
  "run": 1,
  "generation": 1,
  "id": "q-1",
  "revision": 1,
  "title": "When do we ship?",
  "form": {
    "choice": {
      "options": [
        { "id": "friday", "label": "Friday" },
        { "id": "monday", "label": "Monday" }
      ],
      "many": false,
      "custom": false
    }
  },
  "answerable": true,
  "answer_by": "person"
}
```

phux withdraws it at its `until`, if you gave one.

**phux sends**

```json
{
  "type": "block_answer",
  "block": "mnzgkylun5zhgaaaaaaaaaaaay",
  "run": 1,
  "generation": 1,
  "answer": {
    "ask": "q-1",
    "revision": 1,
    "operation": "mnzgkylun5zhgaaaaaaaaaaabu",
    "by": {
      "party": { "principal": "owner" },
      "evidence": "issued",
      "label": null
    },
    "reply": { "choice": { "chosen": ["friday"], "custom": null } }
  }
}
```

You decide whether it counts. The first one you take closes the question
everywhere. To ask under the same `id` again, raise `revision` above the last
one, so an old answer never meets a new question.

**You send**

```json
{
  "type": "answer_taken",
  "block": "mnzgkylun5zhgaaaaaaaaaaaay",
  "run": 1,
  "generation": 1,
  "ask": "q-1",
  "operation": "mnzgkylun5zhgaaaaaaaaaaabu",
  "verdict": "taken"
}
```

Or `{"refused":{"why":"…"}}`, `"too_late"` or `"unknown"`. phux keeps no
questions: after a reconnect, send the open ones again as they were.

### Come back

**The connection drops.** Your room is still in phux, shown as away. Connect
again and give the proof.

**You send**

```json
{
  "type": "creator_register",
  "declaration": {
    "name": "acme.rooms",
    "version": "1.0.0",
    "contract": 1,
    "flavors": [
      {
        "name": "room",
        "title": "Room",
        "opens": false,
        "options_format": "acme.none/1",
        "outputs": [
          {
            "name": "events",
            "delivery": "log",
            "formats": ["text/plain"],
            "watch": { "verbs": ["observe"] }
          }
        ],
        "methods": [
          {
            "name": "phux.tell/1",
            "effect": "write",
            "need": { "verbs": ["input"] },
            "repeat": "once",
            "timeout_ms": 30000
          }
        ],
        "facts": {
          "placeable": true,
          "needs_binding": false,
          "can_be_bound_to": false,
          "can_run_again": false,
          "controllable": false,
          "ends_with": "itself",
          "holds_server": false,
          "converses": true
        }
      }
    ]
  },
  "proof": "Y3JlYXRvcnMAAAAAAAAABGNyZWF0b3JzAAAAAAAAAAU="
}
```

**phux sends**

```json
{
  "type": "creator_ready",
  "generation": 2,
  "proof": "Y3JlYXRvcnMAAAAAAAAABGNyZWF0b3JzAAAAAAAAAAU=",
  "host": "mnzgkylun5zhgaaaaaaaaaaaae",
  "server": "mnzgkylun5zhgaaaaaaaaaaaam",
  "limits": {
    "line": 8388608,
    "record": 65536,
    "snapshot": 4194304,
    "event": 65536,
    "asks": 32,
    "blocks": 4096,
    "credit": 16777216
  },
  "runs": [
    {
      "block": {
        "host": "mnzgkylun5zhgaaaaaaaaaaaae",
        "block": "mnzgkylun5zhgaaaaaaaaaaaay"
      },
      "run": 1,
      "flavor": "room",
      "contributed": null,
      "external": "r-81",
      "state": "running"
    }
  ]
}
```

Announce it again. That is enough to take it back. What you leave out stays as
it was, so this changes nothing but the name:

**You send**

```json
{
  "type": "block_announce",
  "generation": 2,
  "announce": {
    "external": "r-81",
    "flavor": "room",
    "name": "Release plan, week 52"
  }
}
{ "type": "list_done", "generation": 2 }
```

To take something back, name it: `"clear": ["name", "status", "acts_for",
"reach"]`. A name a person gave the block in phux stays, whatever you send.

**phux sends**

```json
{
  "type": "block_announced",
  "external": "r-81",
  "answer": {
    "ok": {
      "known": {
        "block": {
          "host": "mnzgkylun5zhgaaaaaaaaaaaae",
          "block": "mnzgkylun5zhgaaaaaaaaaaaay"
        },
        "run": 1,
        "logs": { "events": 2 }
      }
    }
  }
}
```

phux has your records up to number 2. Go on from 3.

If you leave something out of the list, phux keeps it and shows it as lost. To
end it, see [below](#going-private).

### Someone closes it in phux

**phux sends**

```json
{
  "type": "block_closed",
  "block": "mnzgkylun5zhgaaaaaaaaaaaay",
  "run": 1,
  "generation": 2,
  "gone": { "why": "closed", "how": { "ask": { "within_ms": 1000 } } }
}
```

You must answer; phux repeats this after each reconnect until you do. The room
goes on in your service, so:

**You send**

```json
{
  "type": "block_withdraw",
  "block": "mnzgkylun5zhgaaaaaaaaaaaay",
  "run": 1,
  "generation": 2,
  "why": "archived"
}
```

| Answer | When |
| --- | --- |
| `block_withdraw`, `"archived"` | It goes on, and phux may remember its name |
| `block_withdraw`, `"not_shared"` | It goes on, and phux must forget it |
| `block_ended` | It ended. Always this for something phux asked you to start |
| `block_lost` | You know nothing of it |

If you announce it again you get `closed_here`, unless you add who asked for
it: `"again": {"party": …, "label": …}`, a person.

### Going private

Alice makes the room private. phux must forget everything but your id:

**You send**

```json
{
  "type": "block_withdraw_external",
  "generation": 2,
  "external": "r-81",
  "why": "not_shared"
}
```

This works in any state, also for something that turned private while you were
disconnected. Then send it after you register, **before `list_done`**. Only
leaving it out of the list would keep its name in phux.

## When phux starts things

A flavor with `"opens": true` gets `block_start`. Before you start anything,
**write down `block` and `run`**: the same start may come twice, and must run
once. Answer `block_started` or `block_failed`. Its `why` stays on the tile
until the next start.

After a reconnect, send `run_resumed` for each such run you still have. Each
gets a `run_answered`:

| `answer` | Do |
| --- | --- |
| `{"kept":{"logs":{…}}}` | Go on after those record numbers |
| `"closed_here"` | A `block_closed` comes with it. End the run |
| `{"held_elsewhere":{…}}` | Another program has it. Let go; `block_released` tells you if it leaves |
| `"over"` | End whatever is left of it |

If phux offers a run in `runs` that you know has ended, send `run_resumed` and
then `block_ended` again.

What ended may be started again: [Run it again](./creator-again.md).

`access` in `block_start` is that run's own way into phux. Hand it to the
program, and put it nowhere else.

Does it use ssh? Declare `"uses_ssh_keys": true` on its flavor. Then
`ssh_keys` in `block_start` is a socket. Give it to the program as
`SSH_AUTH_SOCK`, for the keys of whoever [lends theirs](./ssh.md#ssh-agent).
It is missing where the config (`[forward] agent`) turns that off.

## What to remember

| Keep | How long |
| --- | --- |
| `proof` | For good |
| `block` and `run` of everything phux asked you to start | Until phux knows that it ended |
| Finished operations and what you answered | 24 hours |
| Your open questions | Until they are answered |

Write it down before you say it. Then you can be killed at any moment.

You get 16,384 `external` ids: [use few](./creator-jobs.md).

## Credit

Every line after `creator_register` costs its bytes in UTF-8, **without the
line ending**. You begin with `limits.credit`, and `{"type":"credit","bytes":n}`
gives more. When a line does not fit, wait, and keep the order. Sending more
than you have ends the connection.

```ts
/** Lines to phux, in order, and never more than it has room for. */
export class Lines {
  #credit = 0;
  #waiting: string[] = [];

  constructor(private readonly write: (line: string) => void) {}

  /** The first message costs nothing. */
  register(message: object): void {
    this.write(`${JSON.stringify(message)}\n`);
  }

  send(message: object): void {
    this.#waiting.push(JSON.stringify(message));
    this.#flush();
  }

  /** Call this with `limits.credit`, and with the bytes of each `credit`. */
  fill(bytes: number): void {
    this.#credit += bytes;
    this.#flush();
  }

  #flush(): void {
    for (;;) {
      const line = this.#waiting[0];
      if (line === undefined) return;
      const cost = new TextEncoder().encode(line).length;
      if (cost > this.#credit) return;
      this.#credit -= cost;
      this.#waiting.shift();
      this.write(`${line}\n`);
    }
  }
}
```

## Every message

| phux sends | You answer |
| --- | --- |
| `creator_ready` | Your list, then `list_done` |
| `creator_refused` | Nothing. With `"code": "proof"`, register again without one |
| `creator_replaced` | Nothing. **Stop, and tell a person** ([why](#mistakes-we-have-seen)) |
| `block_announced`, `run_answered`, `block_released` | |
| `block_start` | `block_started` or `block_failed` |
| `review_start` | `start_review`, without starting anything |
| `block_read`, `block_call` | `block_result` |
| `block_input` | `input_taken`, if it has an `operation` ([keys](./creator-tiles.md)) |
| `block_view` | `block_cut` |
| `block_answer` | `answer_taken` |
| `block_save` | `block_saved` |
| `block_stop` | `block_ended`, once it has. It may come again after `run_answered` |
| `block_closed` | One of [these](#someone-closes-it-in-phux) |
| `block_resize`, `credit` | |
| `block_watched` | Nothing. [Draw only what is watched](#rules) |
| `refused` | Nothing. Log it: it says which of your messages was wrong, and why |

By yourself you may also send `block_output`, `block_status`, `block_event`,
`block_keep`, `block_ask`, `block_unask`, `block_rebind`, `block_ended`,
`block_withdraw` and `block_withdraw_external`.

The exact JSON of each is in the
[contract's own test](../crates/phux-resource/tests/creator/messages.rs).

## Rules

- **A message you don't know:** answer `unsupported` with its type in `what`,
  and its `request` if it has one. Go on.
- **A field you don't know:** ignore it.
- **Nobody watches an output:** draw nothing for it, and go on with everything
  else. Once `block_watched` says `true`, send what is true then. `block_read` is
  always answered from what is true then.
- **To open a web page for the person**, ask with the form `open_link` and the
  address in `open_in`. Their client opens it on a yes.
- **What `needs_binding` and is not `placeable`** is a part of the block it is
  bound to: it counts as that one, a method that `drives` drives that one, and
  `controllable` is false.
- **Input `for_reader`** comes only if your flavor `knows_reader`. Does another
  program read? Answer `{"no_reader":{"name":"claude"}}`.
- **`bound_to` and `runs_in`** name a block of yours, or the one you run in.
  `block_rebind` adds neither across sessions nor to a shared block. A call may
  bind yours to what it `names` with `"ties": true`, until you answer it.
- **Never send** `evidence`, `token`, `socket`, `credential` or `authority`
  anywhere, or `proof` outside `creator_register`. phux refuses the message.
- **Events are for what happens now and then.** Beyond 400 `block_event` at once
  and 400 a second, phux reads your line more slowly: answers wait too.
- **One end per run**, and nothing about the run after it.
- **An outcome** is `{"exited":{"code":0}}`, `{"signaled":{"signal":9}}` or
  `{"finished":{"ok":true}}`.

## Mistakes we have seen

- **Counting records from 0.** The first is 1.
- **Reconnecting after `creator_replaced`.** Someone started a second copy with
  your proof. If both come back by themselves, neither ever stays.
- **A new `external` on every reconnect.** Each is another block, kept forever.
- **Trusting a name.** `"principal": "owner"` with other evidence than `issued`
  is somebody saying so.
- **Asking again after a lost answer** under a new `operation`. Then it happens
  twice.

## Test yours

A line longer than the `line` in `limits` ends the connection.
At most 32 programs are connected at once. Another one is refused at its first
byte: when you can't write, read what phux said before you give up.

`phux-creator-kit` runs 32 checks against any creator, also one that is a
program of its own. It cuts the connection after every message and tries what
strangers may try. Two small ones that pass are
[its stand-ins](../crates/phux-creator-kit/src/stand_in/).

## From a script

`phux resource open` opens a tile of any creator and prints its
number. `phux resource call` uses a method of it, as its buttons do:

```sh
phux resource open --session work CREATOR/FLAVOR --options '{"some": "setting"}'
phux resource methods @7
phux resource call @7 METHOD '{"an": "argument"}'
```

A dangerous method asks on a terminal, and elsewhere takes `--yes`. A call is made
once. `outcome_unknown` says that the answer did not come, and it may have been
done.
