# The edge

`phux-edge` is everything of phux that touches a network: listeners, dialing, pairing, and the records of who may
come in. It is the Rust code that was in `crates/phux-server`. `phuxd`, the server in [Blood](../../blood/server),
knows no network. It sees connections on this computer, and for each one who is there.

The edge reads frame lengths, and of a way to another computer the first message in each direction. It never looks
at what kind of block a frame is about, so a new kind needs nothing here.

## Two sockets

`phuxd` starts the edge from its own folder and gives it one end of two socket pairs, as descriptors 0 and 1:

- **words** (0): one JSON object per line, in both directions.
- **hands** (1): descriptors, each with one byte. A line with `"fd": true` takes the next one. It is sent first, so it
  is there when the line is read.

The edge moves both away from 0 and 1 at once, closed on exec, so that no `ssh` it starts has them. `phuxd` closes its
ends on exec too, except for its own upgrade, so no shell has them. The first line each way is `{"edge": BUILD}` and
`{"server": BUILD}`. They are always one build: another one is refused. A line that can't be read ends the edge.

## Who is there

A connection is let in here first: TLS or QUIC, then its certificate or token against the records, as today. Only then
does the edge make a socket pair, keep one end, and hand over the other with

```json
{"comes": 7, "fd": true, "who": {"id": "sha256:…", "kind": "human", "for": null, "label": "phone",
 "may": ["observe,input@global"], "looks": false, "until": 1767225600, "shows": null,
 "transport": "quic", "from": "100.64.0.7:50123"}}
```

`may` has the words of a record, worked out here by the same code as today. `looks` and `shows` are for browser
links: it only looks, and at that session or block, if it is older than the link.

Why nobody else can say this:

- It counts only on the two sockets, which have no name and no path. Nobody can connect to them.
- On its public socket `phuxd` goes by the kernel's word for who is there, and believes nothing about identity that is
  said there. What `HELLO` says there can only take rights away.
- The edge can't name the owner. A `who` with no `id`, or with a word in `may` that `phuxd` can't read, is refused.
- The edge can't be traced or have its descriptors taken by other programs of this user (not dumpable on Linux, the
  hardened runtime on macOS).

It is no wall against the edge itself: it runs as the user, and could connect to the public socket as the user's own
program. That is how a hub reaches this computer, and stays as it is.

**Taking back.** The edge watches the records. `{"gone": 7, "why": "revoked" | "expired"}` ends a client at once, whatever it
has sent already; one whose record now gives less has to come again. `phuxd` keeps `until` by its own clock, so an edge
that hangs extends nothing. `{"paired": [who, …]}` lists what everybody who is paired may do, here or not, after each
change, and `null` while that can't be read. `phuxd` needs it before it lets someone move a block to where others gain
by it; with `null` only the owner does.

## Backpressure

The socket pair is all of it. The edge holds one frame for each direction and reads the next when that one is written,
so a slow network fills the pair, then what waits in `phuxd`, and there the rules for any client hold (1 MiB, 32 MiB). The
pair is small (32 KiB) so that a key's answer does not stand behind much. The words carry no bytes of clients, and one
slow connection never holds up another. Limits on handshakes and of 32 connections for each device stay here.

The end goes the same way: `phuxd` writes its last frame and closes. The edge sends the rest, waits up to 2 s for the other
side to hang up, and closes.

## When one of them ends

| What | Then |
| --- | --- |
| The edge dies | Its connections end, as when a network fails, and clients come back by themselves. Nothing that runs is touched. `phuxd` starts it again: at once, then after 1 s, doubling up to 30 s. Until then `phux status` says that nobody can connect from outside. |
| `phuxd` dies | The words end, and the edge exits without another word. It never goes on alone. |
| `phuxd` is upgraded | `{"hold": true}`: who comes waits at the door. `{"hold": false}` if it is called off. Else `{"ends": "restarting"}`: the edge closes its listeners, sends what is left, and exits within 2 s, or is killed by its pid. The new `phuxd` starts its own. Clients from outside connect again, as at an upgrade today. |
| Only the edge is new | There is no such case: both are of one build and are replaced together. |
| There is no edge | `phuxd` works for this computer. A start with `--quic` or `--listen` fails and says why. |

## Ways out

**For a client of `phuxd`** whose first message is `TO` another computer: `phuxd` checks what the client may do and hands the whole
connection over, with what was read of it: `{"carry": 9, "fd": true, "to": "box", "request": 1, "within": null, "had": "…"}`.
`within` is what a paired device may do there at most, and `null` for the owner. From then on no byte of it passes
through `phuxd`. The edge dials, stamps `within` into `HELLO`, and holds the far server to it, as `server/way.rs` does
today. It says `{"reached": "box", "host": "…"}` when it learns which host that is. Taking back works as above.

**For a command** (`phux attach box`, `--remote`) no server is needed. The command starts `phux-edge pipe box` with a
socket pair as descriptor 0. The first line back is empty when it got there, or `sign-in WHY`, `refused WHY` or `lost WHY`, as
with `phux host-pipe` today. Then frames follow as on the local socket. `ssh` can still ask on the terminal. Each new try is
a new pipe. Keys and tokens never come into the command's own process.

**Pairing and records** (`phux pair`, `host`, `workload`) are commands of `phux-edge` that work on the files, as they do now.
The command line passes them on.

## The other words

To the edge: `{"config": true}` (read it again), `{"door": {…}}` (a QUIC door for one attach), `{"links_end": KEY}` (the block of these
browser links is gone). To the server: `{"listeners": […]}`, as `phux status` shows them, after each change, and
`{"computers": […]}`. What needs an answer has a number, `"ask": N`, which comes back with it.

## What stays fixed

X25519MLKEM768 only. An existing P-256 authority goes on working and is never issued anew by itself.
`workload/material.rs` keeps its own check of signatures.
