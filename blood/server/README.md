# phux's server in Blood

`phuxd` takes the arguments of `phux server` and listens where the one in `crates/phux-server` would. It keeps
sessions, tabs and blocks in the [store](../store), runs terminals, lets other programs make blocks, and can be
replaced by another build of itself while everything in it goes on. What it does not have yet: listeners beyond the
Unix socket (`--quic` and its like are refused), and plugins.

One thread owns all state and waits for everything in one poll. `Host` is that state: every step of it takes what
happened and never waits, and it touches no socket, disk or program. Work that blocks has a thread of its own and wakes
the loop.

| Files | What they have |
| --- | --- |
| `main`, `args`, `place`, `home` | the start: arguments, the socket and its lock, the folder of the store |
| `guests` | who comes from another computer |
| `loop`, `conn`, `out` | the loop, one connection, and what waits to be written to it |
| `host`, `asks`, `calls`, `asked`, `data` | who is connected, what they ask, and the methods of blocks and of the host |
| `kept`, `again`, `timers` | changes on their way to the disk, runs that start again, what is due later |
| `views`, `shown`, `sizes`, `leases`, `typing`, `pace` | who looks, at what size, and who may type |
| `makers`, `declared`, `terminals`, `screens` | who makes blocks. Only the last two know what a terminal is |
| `asking`, `looking`, `sessions`, `agent_hosts` | what is asked in a terminal, which program is in front, the logs of agents and what blocks hear of them |
| `answering`, `rights`, `approvals`, `would` | who may answer, and what the owner has to say yes to |
| `heard`, `hooks` | what happens, and the commands that the person has run for it |
| `door`, `spoken`, `written`, `declares`, `programs`, `programs_say`, `announced` | programs that make blocks ([docs/creators.md](../../docs/creators.md)) |
| `starts` | phux's own programs for documents and windows, started when they are needed |
| `upgrades`, `handover`, `terminals_go` | the next server process, and the file that it gets |

The rules of a change are in [`blood/state`](../state), what a client sees of it in [`blood/edge`](../edge), and every
message comes typed from [`blood/wire`](../wire). A change is made on the records, goes to the store, and only then is
anybody told. If the store can't take it, it never was.

What is known of agents in general is in [`blood/agents`](../agents), and which agents there are is data in
[`blood/shipped`](../shipped).

A new kind of block is a creator. No file but its own asks what kind a block is.

`just server-judge` runs phux's own end-to-end tests with the Rust command line and this server. Those in
`tools/src/blood/server-judge.toml` and `server-judge-agents.toml` have to pass.
