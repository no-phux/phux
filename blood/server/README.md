# phux's server in Blood

`phuxd` takes the arguments of `phux server` and listens where the one in `crates/phux-server` would.
It lets clients in, answers `HELLO`, `PING`, `HOST_READ`, `SUBSCRIBE` and `CREATORS_READ`, tells of clients
that come and go, and refuses the rest as an unknown message. It keeps nothing: the host gets a new key with
each start. Terminals, the store, creators in programs of their own and listeners beyond the Unix socket are
still to come. An argument that asks for one of them is refused (`--quic`, `--resume`), or for a first session
only mentioned on stderr.

| File | What it has |
| --- | --- |
| `args.blood` | the arguments |
| `place.blood` | the socket: the lock beside it, its folder, what a dead server left |
| `loop.blood` | the main loop, which owns the sockets |
| `conn.blood` | one connection: what may wait, `HELLO`, the end |
| `host.blood` | the state, and what a client may ask of it |
| `creators.blood` | what can make blocks; a terminal is the first |
| `say.blood` | protocol 2 by hand, until `blood/wire` has all of it |

One thread owns the state and waits for everything in one poll. Nothing in it waits for anything else. A
connection gets one read, a few messages and one write in each round, so a flood from one costs the others a
moment. While more than 1 MiB waits for a client nothing more is read from it, and with 32 MiB it is dropped.
Work that blocks, such as a write of the store, is for a task, which wakes the loop (`Whose.Work`). There is no
task for each client: a task holds a thread while it waits.

A new kind of block is a `Creator`. No other file asks what kind a block is. Its descriptors are in the same
poll (`Whose.Maker`).

`just server-judge` runs phux's own end-to-end tests with the Rust command line and this server. Those in
`tools/src/blood/server-judge.toml` have to pass.
