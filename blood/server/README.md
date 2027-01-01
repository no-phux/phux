# phux's server in Blood

`phuxd` takes the arguments of `phux server` and listens where the one in `crates/phux-server` would. It keeps
sessions, tabs and blocks in the [store](../store), runs terminals, lets other programs make blocks, and can be
replaced by another build of itself while everything in it goes on. What it does not have yet: listeners beyond the
Unix socket (`--quic` and its like are refused), devices and guests, questions that a block asks, hooks and plugins, and
the config file.

One thread owns all state and waits for everything in one poll. `Host` is that state: every step of it takes what
happened and never waits, and it touches no socket, disk or program. Work that blocks has a thread of its own and wakes
the loop.

| Files | What they have |
| --- | --- |
| `main`, `args`, `place`, `home` | the start: arguments, the socket and its lock, the folder of the store |
| `loop`, `conn`, `out` | the loop, one connection, and what waits to be written to it |
| `host`, `asks`, `calls`, `asked`, `data` | who is connected, what they ask, and the methods of blocks and of the host |
| `kept`, `again`, `timers` | changes on their way to the disk, runs that start again, what is due later |
| `views`, `shown`, `sizes`, `leases`, `typing`, `pace` | who looks, at what size, and who may type |
| `makers`, `declared`, `terminals`, `screens` | who makes blocks. Only the last two know what a terminal is |
| `door`, `spoken`, `written`, `declares`, `programs`, `programs_say`, `announced` | programs that make blocks ([docs/creators.md](../../docs/creators.md)) |
| `starts` | phux's own programs for documents and windows, started when they are needed |
| `upgrades`, `handover`, `terminals_go` | the next server process, and the file that it gets |

The rules of a change are in [`blood/state`](../state), what a client sees of it in [`blood/edge`](../edge), and every
message comes typed from [`blood/wire`](../wire). A change is made on the records, goes to the store, and only then is
anybody told. If the store can't take it, it never was.

A new kind of block is a creator. No file but its own asks what kind a block is.

`just server-judge` runs phux's own end-to-end tests with the Rust command line and this server. Those in
`tools/src/blood/server-judge.toml` have to pass.

## When this and the command line are one program

`read_policy` in `policy.blood` runs `phux policy show` from the folder of `phuxd` and trusts its answer. In one program
it has to call the function that the command does, or start its own file again. `phux_beside` must not be asked then: what
it finds could be another `phux`, and that one would say whether this server may run.
