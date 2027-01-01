# The command line

`phux`, in Blood. Only the commands in `cmd/` exist; any other word fails and says so. Nothing falls back to the Rust
program, which is the one that ships.

## Add a command

1. Write `cmd/NAME.blood` with a struct and `pub fn run(c: Name, mut out: phux.Out) -> u8`. [`cmd/rename.blood`](./cmd/rename.blood)
   is a short one.
2. Add one line to the enum of its heading (`cmd/sessions.blood`, `panes.blood`, `maintain.blood`, `scripting.blood`) and
   one to the `match` below it. A heading of your own is a new enum and a line in `cmd/all.blood`.
3. Take it out of `rust` in `tools/src/blood/cli-judge.toml` and out of `verb/later.blood`, and run `just cli-judge`: every
   end-to-end test has to pass but those that the file names, each with its cause.
4. Compare the help: `phux gen-reference-docs --out DIR` has to give the section that `docs/reference/cli.md` has. A tool
   has to be what `crates/phux-mcp/tests/golden/catalog.json` says of it, which a test looks at.

The struct is the only declaration. Its comment is the help, each field is an option or an argument, and the parser,
`--help`, completion, the reference page and the MCP tool are made from it. `verb/derive.blood` lists the attributes.

| To | Write |
| --- | --- |
| take `--json` | `pub json: phux.Json<Answer>` with `@phux.Verb(with: true)`; `Answer` derives `std.Json` and `std.JsonSchema` |
| offer names on Tab | `complete: "targets"`; `link/names.blood` knows what the word means |
| be a tool of `phux mcp` | `tool: "reads"`, `"writes"`, `"acts"` or `"ends"`; the last makes the caller say `confirm` |
| give that tool a parameter | `tool: "timeout_secs"` on the field; one without it is not offered. `schema: r#"{"minimum":1}"#` adds to the schema, and `says: "…"` is for a text that is not the help |
| keep a tool as it was | `tool_name: "phux_ls"` where the command is called otherwise, `any_exit: true` if its document is the answer whatever the exit code. `tool:` on a list of commands makes one tool, whose `action` picks one |
| have a second tool for a command | a struct beside it with the `name` of the command, and a line in `phux.more_tools` (`cmd/all.blood`) |
| read a value of its own kind | `impl cli.Value`, as `phux.Seconds` does |

## Use these

- `phux.link.of(mut out, target)` connects to the server that a TARGET means. `here(mut out, true)` starts one if none runs.
  Then `block`, `blocks`, `session`, `read`, `change`, `type_in`, and `watch` with `news` for what waits. What only reads is
  asked again after a lost connection. A change is not: `change_as` takes an operation id that `became` asks about later.
- `place` (in `blood/config`) knows where the socket, the state and the log of this profile are. The server may ask it too.
- `phux.cfg.in_use()` is the settings, and `phux.cfg.ring_quietly` lets a server that runs read them again. What a plugin is,
  where it is kept and who changes that is in `blood/plugin`; `phux.plugins.seen_on` adds what the server says of it.
- `phux.address.Address` is the only thing that prints `@3`. It has the computer in it, and `local()` gives nothing for a
  block of another one. Never print `wire.Alias`.
- `out` writes. `line`, `table` and `answer` go to stdout; `info`, `ok` and `warn` to stderr, and behind `--json` they wait.
- Fail with `phux.refused(code, message, remedy, exit)`, or `phux.misused` for exit 2. The code is for scripts and stays.

## Not here yet

- QUIC, TLS and iroh: `phux.there` is the one place that goes to another computer, and lets `phux-edge pipe` do it, found
  beside `phux` by `phux.place.edge()`. `phux.far` says which computer a target is on: `link.of` is for a change, `link.of_read`
  for what only shows, and `link.of_here` for what works on this computer alone.
- `phux terminfo host`, which goes over ssh and waits for the same.
- The rules of an administrator (`phux policy`). `place.machine_policy()` says that there are some; what they may forbid is
  refused until they can be read. `verb/later.blood` says which commands to come have to ask.
- `phux update`: a channel's new name (`channel_was`, and `next` in the file of one that says `blood`). When it comes, a dry
  run neither renames the file nor says so, and keeps `channel_was` in its JSON (ffba9b829f).
- The server. A command that needs one starts `phuxd` from the folder that `phux` itself is in, and `phux server` becomes it.
- The store. `phux server restore` has the `phuxd` beside it do the work. How much a 1.x server beside this one still has
  waits for it.
