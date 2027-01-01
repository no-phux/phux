# The edge

`phux-edge` is everything of phux that touches a network: listeners, dialing, pairing, and the records of who may
come in. It is the Rust code that was in `crates/phux-server`. `phuxd`, the server in [Blood](../../blood/server),
knows no network. It sees connections on this computer, and for each one who is there.

The edge reads frame lengths, and of a way to another computer the first message in each direction. It never looks at
what kind of block a frame is about, so a new kind needs nothing here.

## Two sockets

`phuxd` starts the edge from its own folder and gives it one end of two socket pairs, as descriptors 0 and 1:

- **words** (0): one JSON object per line, in both directions.
- **hands** (1): descriptors, each with its number in 8 bytes (little endian). A line with `"fd": N` is about the one
  with that number. Numbers start at 1 in each direction and rise by one. The descriptor is sent first, so it is there
  when the line is read.

Whoever reads such a line takes one descriptor and compares the numbers, also when it then refuses the line: the
descriptor is closed then. If none is there, its number is another one, it came cut (`MSG_CTRUNC`, as when this
process has no descriptor free), it came with fewer bytes, or one is there that no line is about, the two no longer
agree on who is who. Then the edge ends, and all its connections with it. This holds in both directions.

The edge moves both away from 0 and 1 at once, closed on exec, so that no `ssh` it starts has them. `phuxd` closes its
ends on exec, so neither a shell nor its own next program has them. The first line each way is `{"edge": BUILD}` and
`{"server": BUILD}`. They are always one build: another one is refused.

A line that can't be read ends the edge, and so does one of more than 1 MiB, before room is made for it. There is one
exception. Where a line hands over a connection, and that connection's number (`comes` or `carry`) and its `fd` can be
read, anything else wrong with it refuses that connection alone: its descriptor is taken and closed, and the others go on.

[`words/`](words) has examples for both directions, good and bad, and what becomes of each: `taken`, `refused` (that
connection) or `ends` (the edge). The log has its own two, where a line that is `refused` is only left out. The tests of
both sides read them. A new word goes in there first.

`phuxd` starts it as `phux-edge --socket PATH [--listen ADDR] [--quic ADDR] [--connect RELAY] [--phux PROGRAM]
[--resume]`. `PATH` is its own socket, from which the edge knows whether phux 1.x has the ports. `PROGRAM` is `phux`,
which keeps the mail and claims of computers that joined this one. Without it they have none: the edge does not look
for it. The others are as `phuxd` got them, and
`--resume` is there after an upgrade: then an address that can't be had is no reason to end. `--hub` is not passed on, as
the computers that are linked are always reached. It reads the person's config and the machine's policy itself. Where they
do not allow a start, or an argument can't be read, it ends before its first line, with a status that is not 0 and the
reason on its stderr.

## Who is there

A connection is let in here first: TLS or QUIC, then its certificate or token against the records, as today. Only then
does the edge make a socket pair, keep one end, and hand over the other with

```json
{"comes": 7, "fd": 7, "who": {"id": "sha256:…", "kind": "human", "for": null, "label": "phone",
 "may": ["observe,input@global"], "looks": false, "until": 1767225600, "shows": null,
 "transport": "quic", "from": "100.64.0.7"}}
```

`may` has the words of a record, as [scopes](../../docs/remote.md#who-can-do-what) are written, also those that the
owner is asked about each time. They read back as exactly the same rights. `looks` and `shows` are for browser links:
it only looks, and at one thing, `{"only": "session:KEY" | "resource:KEY", "made": MS}`. `made` is when the link was
made. What is newer than that is not shown, as it is something else under the same key. `from` has no port, and is
`null` where a relay hides the address.

`until` is in **seconds** since 1970, `made` in **milliseconds**, as blocks have it. `label` is `null` where there is no
name, and never empty.

Every field is always there. One that means more rights when it is empty says so in words: `"until": null` has no end,
`"shows": null` is not held to one thing, `"for": null` acts for nobody else, `"looks": false` may do more than look.
Where one is missing, unknown or of another type, that connection is refused, and the others go on. So is one whose
`who` does not fit in a line: nothing in it is ever left out or made `null` for room. The same holds for `within` in
`carry`, where `null` is the owner.

Why nobody else can say this:

- It counts only on the two sockets, which have no name and no path. Nobody can connect to them.
- On its public socket `phuxd` goes by the kernel's word for who is there, and believes nothing about identity that is
  said there. What `HELLO` says there can only take rights away.
- The edge can't name the owner. A `who` with no `id`, or with a word in `may` that `phuxd` can't read, is refused.

It is no wall against the edge itself: it runs as the user, and could connect to the public socket as the user's own
program. That is how a hub reaches this computer, and stays as it is.

Nor is it one against other programs of this user that may trace it or take its descriptors. Such a program can
already reach the public socket as the user, so it gains little. The exception is a program that `phuxd` knows by its
process and gives less, as one in a block. Today's server has the same limit. On Linux the edge makes itself not
dumpable, which closes this way there.

**Taking back.** The edge watches the records while somebody is here. Somebody who left may still have something here on
the word of a record; for that `phuxd` says `{"watch": true}`, and `false` when nobody has. A record that was renewed
gives `{"stays": 7, "until": …}`. `{"gone": 7, "why": "revoked" | "expired"}` ends a client at once,
whatever it has sent already; one whose record now gives less has to come again. `phuxd` keeps `until` by its own
clock, so an edge that hangs extends nothing. While it watches, `{"paired": [{"id": …, "kind": …, "for": …, "may": […]}, …]}`
lists what everybody who is paired may do, here or not, after each change, with just these four fields. It is `null`
when nothing is watched, when that can't be read, and when it does not fit in a line.

**Who is paired.** Before `phuxd` lets someone move a block to where others gain by it, or put something else in a block
that a key starts, it asks `{"paired": null, "ask": 6}`. The answer is from the files at that moment: everybody with a
record that counts, also where no listener lets them in now. Nobody was ever paired: that is `[]`. `starts` has the
links to start a block, in use or not. Both are `null`, with `why`, when only one of them can't be read or
they do not fit in a line. Then only the owner does such things.

**When the records can't be read.** As today. Nobody new comes in on a record that can't be read. Those who are
connected stay while it is only for a moment, and for 5 s (`REGISTRY_GRACE`) when the file is missing, broken or open
to others; then all who are here on its word end. Their `until` counts all the time. The list of browser guests and
the tokens give no verdict while they can't be read, so those stay until their end, as today.

**When the watching stops.** Stricter than today. Watching runs in the one loop that lets people in and it reports
each round, every 250 ms while somebody is here. If it panics, returns, or has not finished a round for 10 s, the edge
exits, and with it every connection that it vouched for. `phuxd` starts a new one.

## Backpressure

The socket pair is all of it. The edge holds one frame for each direction and reads the next when that one is written,
so a slow network fills the pair, then what waits in `phuxd`, and there the rules for any client hold (1 MiB, 32 MiB).
The pair is small (32 KiB) so that a key's answer does not stand behind much. The words carry no bytes of clients, and
one slow connection never holds up another. Limits on handshakes and of 32 connections for each device stay here.

The end goes the same way: `phuxd` writes its last frame and closes. The edge sends the rest, waits up to 2 s for the
other side to hang up, and closes.

## When one of them ends

| What | Then |
| --- | --- |
| The edge dies | Its connections end, as when a network fails, and clients come back by themselves. Nothing that runs is touched. `phuxd` starts it again: at once, then after 1 s, doubling up to 30 s. Until then `phux status` says that nobody can connect from outside. |
| `phuxd` dies | The words end, and the edge exits without another word. It never goes on alone. |
| `phuxd` is upgraded | `{"hold": true}`: who comes waits at the door. `{"hold": false}` if it is called off. Else `{"ends": "restarting"}` (`"stopping"` at a normal end): the edge closes its listeners, sends what is left, and exits. `phuxd` waits for that before its exec, for 2 s at most, and then kills it by its pid, so that the new program has no child that it does not know. The new `phuxd` starts its own. Clients from outside connect again, as at an upgrade today. |
| Only the edge is new | There is no such case: both are of one build and are replaced together. |
| There is no edge | `phuxd` works for this computer. A start with `--quic` or `--listen` fails and says why. |

## Ways out

**For a client of `phuxd`** whose first message is `TO` another computer: `phuxd` checks what the client may do and
hands the whole connection over, with what was read of it: `{"carry": 9, "fd": 4, "guest": 7, "to": "box", "request": 1,
"within": ["observe@host"], "had": "…"}`. `guest` is the number that the device got in `comes`, and `null` for a program
here. `within` is what a device may do there at most, and `null` for the owner. A line with a `guest` and no `within` is
refused, as a device is never the owner, and so is one whose `guest` has left or has to go. This is only for
a connection whose very first message is `TO`, so `phuxd` owes it no answer then, and has said nothing on it. `had` is
what was read behind that message, in base64: 64 KiB at most, which is one read. With more the connection is refused.
From then on no byte of it passes through `phuxd`. The edge dials, stamps `within` into `HELLO`, and holds the far
server to it, as [`hub/way.rs`](src/hub/way.rs) does. It says `{"reached": "box", "host": "…"}` when it learns which host that
is. When the record of `guest` is taken back, its way ends at once.

**For a command** (`phux attach box`, `--remote`) no server is needed. The command starts `phux-edge pipe box` with one end of a
socket pair as descriptor 0, and with `pipe --start box` a server is started there if none runs. `phux-edge sign-in box`
only opens the way, which stays open a while for whoever comes next. The first line back is empty when it got there, or `sign-in WHY`, `refused WHY` or `lost
WHY`, as with `phux host-pipe`, which is the same code ([`pipe.rs`](src/pipe.rs)) behind a socket that the caller listens on. Then frames follow as on the local socket. `ssh` can still ask on the terminal.
Each new try is a new pipe. Keys and tokens never come into the command's own process.

Over QUIC a 1.x server hangs up on a 2.0 client before its refusal is out. So a command whose pipe ended without a word
asks with `phux-edge is-old box`, which says hello as a 1.x client would and ends. It takes the same way as `pipe`, with
the same keys and the same machine policy, but never ssh: it asks nobody to sign in, starts no server and writes nothing.
Its exit code is the answer, and stderr has the reason of 1 and 2:

| Exit code | Meaning |
| --- | --- |
| 0 | A 1.x server answers there. |
| 1 | It could not be asked: nobody knows the computer, it is not reached over QUIC, the machine policy forbids it, the key is refused, or it hung up again without an answer. |
| 2 | The command was wrong, as for a `phux-edge` that does not know `is-old`. |
| 3 | Nobody answers there within 5 s. |
| 4 | A server answers, and it is not of 1.x. |

So only 0 means old, and only 3 means away.

**Pairing and records** (`phux pair`, `host`, `workload`) are commands of `phux-edge` that work on the files, as they
do now. The command line passes them on.

## The log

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

- Nothing that happens waits for the log, and a server without one goes on. `phuxd` keeps lines until they are written, as
  many as it has room for, and `phux doctor` says when there are gaps.
- A line that can't be read is left out, and so is one whose number is not above the last one. How many that were is in
  a summary with the action `unread` or `old`, before the log says `wrote` for any of them.
- The number of a line that can't be read counts only when it is the next one.
- When the log dies between writing and saying so, a line can be there twice. A record has no place for `n`, and its
  format does not change for this.
- Two processes see things, so times can go back a little from one record to the next. The chain goes by the number.

The edge says to `phuxd` what it saw, `{"audit": {"kind": …, "actor": …, "action": …, "target": …, "outcome": …,
"detail": {…}}}`: who was refused, where it listens, which records came and went. `phuxd` puts its own time to it, and
passes it on with its own.

- Anybody can be refused as often as they like. The same refusal, by address and reason, is told once; then it is only
  counted for a minute, and told once more with `"times"`. After 64 different ones in that minute the rest are counted
  as one, with no address. So no stranger can fill the words or the log. This is new: today each is a record.
- What was on its way when the edge dies is lost. `phuxd` then has a record written that the edge ended, so the gap shows.
- Commands that pair or take back write the records and nothing in the log, as today. A server that runs sees the
  change when it reads them next, within 250 ms while a device is here and else when one comes, and logs that. What was
  changed while none ran is where the next one starts from, and is not in the log.

## The other words

What needs an answer has a number, `"ask": N`, which comes back with it. An answer that can fail has a `why` for a person,
which is `null` when it did not.

| To the edge | What it does, and says |
| --- | --- |
| `{"blocks": {"host": KEY, "there": [KEY, …]}}` | Right behind the greeting, but never from a server whose store is only for now: that would end everybody whom the real one invited. All else works without it. It says every block that this host has, with those that were closed and can still come back. Whoever was invited to one that is not there has nothing left, and nobody has who was invited by a store that was here before. Where they do not fit in a line, `there` is `null` and never a part of them: then nobody is ended by it, but the rest holds. |
| `{"links_end": KEY}` | The block is gone for good. So are the browser links to it, and whoever was invited to nothing else. |
| `{"listeners": null, "ask": 3}` | `{"listeners": […], "ask": 3}`, as `phux status` shows them. Without a number the edge says it after each change. Only the answer has the replies that lately could not leave this computer: those change all the time. |
| `{"paired": null, "ask": 6}` | `{"paired": [{…}], "starts": [{"id": …, "block": KEY}], "tailnet_owner": false, "why": null, "ask": 6}`: who is paired, here or not. `tailnet_owner` says whether the owner's own devices come in by who they are on the tailnet; they have no record, so they are not in the list. |
| `{"computers": null, "ask": 3}` | `{"computers": […], "why": null, "ask": 3}`: what runs on each computer that is linked, or why it is away. It takes 3 s at most. Where there is too much for a line, the computers with the most are named without it, and `why` in each says so. |
| `{"config": null, "ask": 4}` | It reads the config again, and links the computers that it names now: `{"config": true, "why": null, "ask": 4}`. |
| `{"door": {"port_range": null, "linger_secs": 0}, "ask": 5}` | It opens a way in over QUIC for one `phux attach --ssh`, for paired devices that have its token: `{"door": {…}, "why": null, "ask": 5}`. Who may ask for it is up to `phuxd`. The token is for who asked alone, and never in a log. |
| `{"grant": {…}, "ask": 9}` | `{"grant": true, "why": null, "ask": 9}`, or `false` and why nothing could be posted to that. |
| `{"push": {"to": {…}, "waiting": 2, "working": 1}}` | It posts both counts there, once. There is no answer. |

**Phones that are away.** A phone says with `host.away` where to post while its app is closed: `gateway`, `grant` (a secret)
and `host`. `phuxd` asks with `grant` whether that is of use, and gives the phone the `why` if not. It keeps what the
phone left in its store, next to who left it, and never prints it. Whom to tell, and when, is up to `phuxd`, as
[`absent.rs`](../phux-server/src/server/absent.rs) has it:

- Every 5 s it compares both counts with what it last sent for each device, and says `push` only where they differ.
- Nothing goes to a device while the connection on which it said that is there. When it comes back and goes again, it is
  told anew.
- Whoever left it must still be able to ask for it now. Who that is decides how `phuxd` knows:
  - the owner on this computer always can;
  - the owner's device by its name on the tailnet (the id that `is_tailnet_owner_id` knows) can while `tailnet_owner` in
    the answer to `paired` is `true`, and is forgotten when it is `false`. It is never in the list;
  - any other can while it is in that list and may approve. Else it is forgotten.

  While `paired` is `null`, or there is no answer, nothing is sent on a record, and nobody is forgotten for it.
- The edge posts one at a time to each phone. What comes meanwhile waits, and only the newest of it is posted.

Two counts are all that leaves this computer. No other field can be said, so no name, question or text of a pane gets
into a push, or into the log of one. Whether this computer may post at all is in the administrator's policy, which the
edge reads each time. So `phuxd` needs an edge too where a device left something and nobody listens.

## What stays fixed

X25519MLKEM768 only. An existing P-256 authority goes on working and is never issued anew by itself.
`workload/material.rs` keeps its own check of signatures. 