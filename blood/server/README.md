# phux's server in Blood

`phuxd` takes the arguments of `phux server` and listens where the one in `crates/phux-server` would. It keeps
sessions, tabs and blocks in the [store](../store), runs terminals, lets other programs make blocks, and can be
replaced by another build of itself while everything in it goes on. What it does not have yet: listeners beyond the
Unix socket (`--quic` and its like are refused). Settings in Lua need nothing here: no server runs Lua, `phux lua` does.

One thread owns all state and waits for everything in one poll. `Host` is that state: every step of it takes what
happened and never waits, and it touches no socket, disk or program. Work that blocks has a thread of its own and wakes
the loop.

| Files | What they have |
| --- | --- |
| `main`, `args`, `address`, `home` | the start: arguments, the socket and its lock, the folder of the store |
| `guests` | who comes from another computer |
| `settings`, `panes` | what the settings say, when they are read again, and what programs in terminals meet |
| `looks`, `checkouts`, `files`, `files_apart` | what the computer is asked ([`blood/machine`](../machine) finds it out), on threads beside the loop |
| `finds`, `buttons`, `clipboards`, `awake`, `linked` | search in folders, mouse buttons of who leaves, copy and paste of linked computers, no sleep, and what linked computers are called |
| `away` | what a phone hears while it is away |
| `shares` | folders that several work in ([`blood/share`](../share) does what is asked), on threads too |
| `reach`, `ports`, `forwards` | ports for a client elsewhere: where it may get to, who listens, and the bytes of each connection |
| `lends`, `key_lines` | the ssh keys that a client lends to programs here, and the socket where those ask |
| `searches`, `hits` | text in what blocks hold, a part at a time |
| `loop`, `conn`, `out` | the loop, one connection, and what waits to be written to it |
| `host`, `asks`, `calls`, `asked`, `data` | who is connected, what they ask, and the methods of blocks and of the host |
| `kept`, `again`, `timers` | changes on their way to the disk, runs that start again, what is due later |
| `views`, `shown`, `sizes`, `leases`, `typing`, `pace` | who looks, at what size, and who may type |
| `makers`, `declared`, `terminals`, `screens` | who makes blocks. Only the last two know what a terminal is |
| `asking`, `looking`, `sessions`, `agent_hosts` | what is asked in a terminal, which program is in front, the logs of agents and what blocks hear of them |
| `talks`, `talking`, `talk_finds`, `beside/talkers` | the conversation with an agent, through the program of a plugin that reads it or reaches the agent |
| `answering`, `rights`, `approvals`, `would` | who may answer, and what the owner has to say yes to |
| `door`, `spoken`, `written`, `declares`, `programs`, `programs_say`, `announced` | programs that make blocks ([docs/creators.md](../../docs/creators.md)) |
| `interpreter`, `browser` | a second socket for programs of another protocol, and the one of terminal-browser |
| `starts` | which program makes what, phux's own and those of plugins, and who waits for one |
| `upgrades`, `becomes`, `taken_up`, `handover`, `terminals_go` | the next server process, and the file that it gets. [From an older phux](./FROM-1X.md) |
| `beside/` | the programs that run beside the server: `runs` has them all, `keeper` decides for plugins (`plan`), `lasting` and `hooks` say when one runs, `orphans` ends those of a server that was killed, `found` asks the shell which agents there are, `report` says how they are |

The rules of a change are in [`blood/state`](../state), what a client sees of it in [`blood/edge`](../edge), and every
message comes typed from [`blood/wire`](../wire). A change is made on the records, goes to the store, and only then is
anybody told. If the store can't take it, it never was.

What is known of agents in general is in [`blood/agents`](../agents), and which agents there are is data in
[`blood/shipped`](../shipped).

A program that the system ends together with the server ended with it, and begins again with the next one. Nobody can tell
apart who sent the signal, so one that somebody ends with `kill`, from outside of phux and less than a second before the
server ends, is there again too.

A new kind of block is a creator. No file but its own asks what kind a block is.

`just server-judge` runs phux's own end-to-end tests with the Rust command line and this server. Those in
`tools/src/blood/server-judge*.toml` have to pass. Those in `server-judge-edge.toml` need `phux-edge` beside the server.
`just server-judge --late` runs the listed ones with a disk that takes 300 ms more for each change: what counts on a quick
one fails there. Run it before a part of the server lands.
Those in `server-judge-browser.toml` count only where `CHROME` names a browser, which it has to in CI; that file says how to run them.
CI judges this and the command line (`just cli-judge`) with each change: `.github/workflows/blood-judge.yml`.

## When this and the command line are one program

`read_policy` in `policy.blood` runs `phux policy show` from the folder of `phuxd` and trusts its answer. In one program
it has to call the function that the command does, or start its own file again. `phux_beside` must not be asked then: what
it finds could be another `phux`, and that one would say whether this server may run.
