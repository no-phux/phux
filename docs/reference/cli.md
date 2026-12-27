# Command line

The `--help` text of every `phux` command.

<!--
GENERATED FILE - do not edit. A unit test byte-compares this page
against `phux gen-reference-docs` output and fails on any drift, so
hand edits do not survive. Regenerate with `just docs-gen`.
-->

One section per command, in the order `phux <command> --help` would print them. The version line and hidden subcommands are left out.

## `phux`

```text
phux
A terminal multiplexer whose server you can drive from code.

Usage: phux [FLAGS] [SUBCOMMAND]

Sessions:
  attach        Attach to a session, here or on a registered host [aliases: a]
  new           Create a session and attach to it
  ls            List sessions [aliases: list]
  kill          Kill a session, tab, pane, or the server
  rm            Remove a stopped pane, or delete an empty session
  detach        Detach clients from a session
  rename        Rename a session or a pane
  restore       Relaunch every pane a server restart ended
  project       Open a project session from a trusted recipe [aliases: p]
  relaunch      Start a stopped pane again
  organize      Put every pane in the session it belongs in
  worktree      Manage git worktrees and their bound sessions
  archive       Export sessions to an archive file, or import one

Tabs and panes:
  spawn         Create a pane without attaching
  snapshot      Read a pane's screen, or a document, as text or JSON
  send-keys     Send keys to a pane
  paste         Paste text into a pane [aliases: send]
  run           Run a command in a pane and capture its exit code
  wait          Block until a pane meets a condition
  watch         Stream a pane's events as they happen
  resize        Set a pane's grid size
  mv            Move a pane into another session, or beside another pane
  search        Find text across every pane
  upload        Upload a local file without attaching or submitting input
  tag           Read and write pane tags (address them with #tag)
  on            Run a local command on each matching live pane event
  swap-pane     Swap two panes in a layout
  insert-pane   Insert an existing pane into a layout
  slot          Stack several panes in one slot, one shown at a time
  lock          Lock a tab against closing
  unlock        Unlock a tab so it can be closed again
  git           Read the Git checkout a pane is in
  open-url      Ask to open a link on your own machine
  native        Show one pane in a native terminal window
  clipboard     Copy to or paste from your own clipboard
  reopen        Bring back the pane, tab or session closed last
  pane          Name a pane so a person or another agent can reach it

Agents:
  agent         See and drive the agents running in panes
  launch        Start an agent integration in a new pane
  ask           Report that an agent is waiting on a human
  signal        Send a signal to a pane's process group
  mission       Track tasks in the local work store
  mail          Send, read, and acknowledge mail between agents
  claim         Claim paths so other agents leave them alone
  approvals     List actions held for approval
  take          Take exclusive input control of a pane for a while
  give          Give back input control taken with `take`
  pick          Offer a list in the attached client and print the choice
  chat          Talk with a friend or agent over native phux mail
  notify        Post a note for a pane, shown as a toast
  notify-mode   Mute or unmute a pane's notifications
  seen          Mark a pane seen on every client
  approve       Approve a held action
  deny          Deny a held action
  credentials   Use 1Password credentials with one-time approval

Machines:
  host          Add and manage the machines phux reaches [aliases: machine]
  server        Run a server in the foreground
  service       Keep a server running across logout and reboot
  pair          Mint, rotate, revoke, list, or prune remote credentials
  cp            Copy one file between hosts
  forward       Forward ports or your ssh-agent to or from the server
  policy        Show what this machine's administrator turned off
  download      Download a file from a server or another computer
  share         Read and write a share, or mint and revoke a grant
  relay         Run a relay, enroll routes, or connect a server to one
  workload      Manage the mTLS workload authority
  fleet         Manage signed fleet reports and work assignments

Recording:
  rec           Record a pane to a cast, GIF, or APNG
  play          Play a recording back as a live pane

Maintain:
  status        Report the running server: pid, uptime, clients
  doctor        Diagnose the install: config, socket, server
  logs          Show where the logs live, or tail one
  report        Capture or list local bug reports [aliases: bug]
  config        Inspect, scaffold, and reload the config file
  update        Download and install a phux release
  upgrade       Switch the running server to the installed binary
  version       Show this client's and the server's versions
  channel       Show or switch the release channel
  plugin        Manage plugin manifests in the config
  theme         Install, list, and select colour themes
  migrate       Have your coding agent bring your terminal keys into phux
  audit         Read and verify this host's signed audit log
  omarchy       Fit phux into an Omarchy desktop
  perf          Show the server's performance telemetry
  lua           Run Lua configuration, plugins, and scripts
  terminfo      Install xterm-phux, the terminfo entry for panes

Scripting:
  api           Discover and call this server's public operations
  mcp           Serve MCP tools over stdin and stdout
  skill         Print the agent skill this binary ships with
  completion    Print or install a shell completion script
  process       Start, inspect or stop a local process
  terminal      Create and place panes from JSON; read creation receipts
  resource      Inspect a resource or wait for its process to exit
  runtime-info  Inspect this binary's protocol and capabilities
  whoami        Report who this connection is to the server
  man           Print the phux(1) manual page

Flags:
      --rec <PATH>        Record this session (.cast, .gif, or .apng)
      --rec-format <FMT>  Recording format, overriding PATH's extension
                          [possible values: cast, gif, apng]
      --socket <PATH>     Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>      Colour: auto (default), always, never
      --skill [SCOPE]     Print agent guidance and exit
                          [possible values: quick, agent, terminal, full]
      --remote <HOST>     Attach to a phux server on another machine
      --capabilities      Print machine-readable capabilities (with --json)
  -h, --help              Print help
  -V, --version           Print version

Learn more:
  phux help all            Every command by group, and the global options
  phux <command> --help    Flags and examples for one command
  phux help targets        How TARGET names sessions, tabs, panes, agents
  phux help json           What --json prints, for scripts
  phux help remote         Run a command against another machine
  phux help environment    Environment variables phux reads
  phux help exit-codes     Exit statuses, for scripts
```

## `phux agent`

```text
See and drive the agents running in panes

Inference (`list`/`show`/`explain`) reports the agent phux infers is running in
each pane. `set`/`clear` write and delete an explicit per-pane agent identity
that overrides inference.

Usage: phux agent <SUBCOMMAND>

Commands:
  answer            Answer a pane's pending agent question by validated choice
  app               Launch an application and mirror it as resources
  clear             Clear a pane's declared agent identity
  display           Give a command a private display that starts when a GUI app
                    connects
  doc               Read, follow, and produce a pane's typed document
  emit              Append one record to a pane's agent session
  explain           Explain the evidence behind one pane's state
  fork              Fork a pane's agent conversation into a new pane beside it
  install-claude    Make plain `claude` launch inside phux and declare its
                    identity
  install-shim      Make plain agent commands (`claude`, `codex`, `opencode`,
                    `pi`) launch inside phux
  list              List every pane's detected or declared agent and current
                    state [aliases: ls]
  log               Read a pane's agent session stream
  native-command    Send a typed SDK intent to the exact `AgentSession` and
                    activation
  page              Mirror and drive a browser page over the Chrome debugging
                    protocol
  prompt            Hand an agent a turn's worth of work, with a delivery
                    receipt
  question-receipt  Read a previously submitted response receipt without
                    resending
  questions         Read current questions from the server, without reading a
                    title or transcript
  report-state      Report hook-sourced lifecycle evidence to the pane's
                    detector
  respond-question  Respond to an exact structured question as a human; never
                    types into a pane
  send-keys         Send keys to a pane, but only if it still hosts the expected
                    agent
  session           Open or close a pane's agent session (an `AgentSession`
                    resource)
  set               Declare the agent identity and state associated with a pane
  show              Show inferred state for one pane
  start             Start an agent inside an existing shell pane, and return
                    when it is ready for input
  surface           Read, follow, and mirror a pane's pixel surface
  tree              Read, follow, and mirror a pane's accessibility tree
  uninstall-claude  Remove the claude-in-phux shim and shell activation
  uninstall-shim    Remove agent shims; the shell rc block goes with the last
                    one
  usage             Show the AI plan limits this host can see
  wait              Block until a pane's agent TRANSITIONS into a lifecycle
                    state
  help              Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux agent list

    $ phux agent show @7

    $ phux agent prompt --wait @7 "run the tests and fix failures"
```

## `phux agent answer`

```text
Answer a pane's pending agent question by validated choice

Replies with one of the suggestions the asking agent published in its `asked`
event, unless you pass `--allow-unlisted`. `--id` is required and the pane must
still be asking that exact question: a stale id or a pane that is not asking is
refused with nothing written. The answer rides one acknowledged, idempotent
input batch.

Usage: phux agent answer <FLAGS> <TARGET>

Arguments:
  <TARGET>  Target selector (resolves to one pane).

Flags:
      --id <ID>         The id of the ask being answered, as carried by the
                        `asked` event. Required: answering "whatever is being
                        asked right now" is a level read, and a level read
                        cannot tell one question from the next.
      --choice <N>      Send the Nth published suggestion, 1-based, verbatim.
      --text <TEXT>     Send exactly this text. Refused when the ask published a
                        suggestion set and this is not in it (see
                        `--allow-unlisted`).
      --allow-unlisted  Permit a `--text` answer outside the ask's published
                        suggestions.
      --json            Print JSON instead of text (`phux help json`).
  -h, --help            Print help

Global flags:
      --socket <PATH>   Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>    Colour: auto (default), always, never
```

## `phux agent app`

```text
Launch an application and mirror it as resources

An application as resources: launched, mirrored from its own pane, and quit with
it. `phux spawn --app` is the short form.

Usage: phux agent app <SUBCOMMAND>

Commands:
  run   Launch an application and mirror it into this pane until it quits
  help  Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent app run`

```text
Launch an application and mirror it into this pane until it quits

Killing the pane quits the app. `phux spawn --app` runs this in a new pane.

Usage: phux agent app run [FLAGS] <NAME> [ARGS]…

Arguments:
  <NAME>   The application: its name on macOS (`TextEdit`), a command or a
           `.desktop` id on Linux; with `--browser`, the browser (`chrome`,
           `chromium`, or a path).
  [ARGS]…  Arguments for the application; they follow `--`.

Flags:
      --browser [URL]        Launch the browser NAME with a fresh profile and a
                             debugging port, open URL (default `about:blank`),
                             and mirror the page.
      --headless             Keep the app off your screen: a browser draws
                             nothing on screen; on Linux any other app runs in
                             its own headless sway display, which is mirrored
                             whole and ends with the app.
      --interval <DURATION>  How long between captures and tree reads (each
                             mirror's default when absent). A bare number is
                             milliseconds.
      --format <FORMAT>      Frame encoding: jpeg by default for a page mirror,
                             png for a window or display mirror. JPEG frames are
                             several times smaller; viewers older than JPEG
                             support (the desktop app before 0.1.0-alpha.17)
                             show them as invalid.
                             [possible values: png, jpeg]
      --quality <Q>          JPEG quality, 1 to 100 (default 70).
      --max-width <PX>       Scale frames down to at most this many pixels wide.
      --dry-run              Print what would be launched and exit, launching
                             nothing.
      --pane <PANE>          The pane the documents bind to; this process's own
                             pane when absent.
      --parent-pid <PID>     Quit the app and exit once this process is gone, as
                             the app that launched the helper passes its own.
  -h, --help                 Print help

Global flags:
      --socket <PATH>        Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>         Colour: auto (default), always, never
```

## `phux agent clear`

```text
Clear a pane's declared agent identity

Deletes the agent record, then reads it back. Exits 1
(`agent_record_unconfirmed`) when a record is still there or the server refused
the read.

Usage: phux agent clear [--json] [TARGET]

Arguments:
  [TARGET]  Target selector (resolves to one pane). `.` or none: the pane this
            runs in, else the focused pane.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent display`

```text
Give a command a private display that starts when a GUI app connects

Linux only. GUI apps the command starts open on a headless sway of their own,
mirrored from this pane, never on your screen. `phux spawn --display` is the
short form.

Usage: phux agent display <SUBCOMMAND>

Commands:
  run   Run a command whose GUI apps open on a private display
  help  Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent display run`

```text
Run a command whose GUI apps open on a private display

The command (your shell when none) gets `WAYLAND_DISPLAY` aimed at a socket phux
owns, and no `DISPLAY`. The first GUI app to connect starts a headless sway,
mirrored from this pane as a display surface; later apps share it. Nothing runs
until then. The display ends with the command. Linux only; needs sway.

Usage: phux agent display run [FLAGS] [COMMAND]…

Arguments:
  [COMMAND]…  The command and its arguments; they follow `--`.

Flags:
      --interval <DURATION>  How long between captures. A bare number is
                             milliseconds.
      --format <FORMAT>      Frame encoding: jpeg by default for a page mirror,
                             png for a window or display mirror. JPEG frames are
                             several times smaller; viewers older than JPEG
                             support (the desktop app before 0.1.0-alpha.17)
                             show them as invalid.
                             [possible values: png, jpeg]
      --quality <Q>          JPEG quality, 1 to 100 (default 70).
      --max-width <PX>       Scale frames down to at most this many pixels wide.
  -h, --help                 Print help

Global flags:
      --socket <PATH>        Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>         Colour: auto (default), always, never
```

## `phux agent doc`

```text
Read, follow, and produce a pane's typed document

A typed document is a pane's child resource that a producer feeds with whole
documents of the content type it was opened with (Markdown, SVG, CSV, JSON,
PNG...). Needs `TYPED_DOCUMENT`.

Usage: phux agent doc <SUBCOMMAND>

Commands:
  folder         Keep a directory listed as a Markdown document, refreshed on
                 change
  follow         Write every document as it arrives
  notifications  Keep this host's desktop notifications as a Markdown document
  open           Open a document under the pane its producer runs in
  publish        Replace the document from a file, or stdin
  serve          Produce a document over a pipe until stdin ends
  snapshot       Write the newest document to a file, or stdout
  help           Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent doc folder`

```text
Keep a directory listed as a Markdown document, refreshed on change

A `navigate` intent opens a subdirectory.

Usage: phux agent doc folder [FLAGS] <PATH>

Arguments:
  <PATH>  The directory.

Flags:
      --name <NAME>          A name for the document; the directory's name when
                             absent.
      --pane <PANE>          The parent pane; this process's own pane when
                             absent.
      --interval <DURATION>  How long between rereads (default 2s). A bare
                             number is seconds.
  -h, --help                 Print help

Global flags:
      --socket <PATH>        Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>         Colour: auto (default), always, never
```

## `phux agent doc follow`

```text
Write every document as it arrives

Usage: phux agent doc follow [FLAGS] <TARGET>

Arguments:
  <TARGET>  The document resource.

Flags:
      --out <PATH>          Where each document goes, replacing the file; stdout
                            when absent.
      --timeout <DURATION>  Give up after this long. A bare number is seconds.
      --json                Print JSON instead of text (`phux help json`).
  -h, --help                Print help

Global flags:
      --socket <PATH>       Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>        Colour: auto (default), always, never
```

## `phux agent doc notifications`

```text
Keep this host's desktop notifications as a Markdown document

Linux only: reads freedesktop Notifications on the session bus.

Usage: phux agent doc notifications [FLAGS]

Flags:
      --name <NAME>    A name for the document (default `notifications`).
      --pane <PANE>    The parent pane; this process's own pane when absent.
      --keep <N>       How many to keep, newest first (default 50).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent doc open`

```text
Open a document under the pane its producer runs in

Usage: phux agent doc open <FLAGS> <TARGET>

Arguments:
  <TARGET>  The parent pane.

Flags:
      --type <MIME>    The content type, a MIME type such as `text/markdown`.
      --name <NAME>    A name for the document.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent doc publish`

```text
Replace the document from a file, or stdin

Usage: phux agent doc publish [--file <PATH>] [--json] <TARGET>

Arguments:
  <TARGET>  The document resource.

Flags:
      --file <PATH>    The document; stdin when absent.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent doc serve`

```text
Produce a document over a pipe until stdin ends

Each stdin line `{"text": ...}` or `{"base64": ...}` replaces the document;
stdout prints an `opened` line, then one `input` line per viewer intent.

Usage: phux agent doc serve <FLAGS>

Flags:
      --type <MIME>    The content type, a MIME type such as `text/markdown`.
      --name <NAME>    A name for the document.
      --pane <PANE>    The parent pane; this process's own pane when absent.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent doc snapshot`

```text
Write the newest document to a file, or stdout

Text goes out with control characters shown as signs; a binary document goes
only into a pipe.

Usage: phux agent doc snapshot [--out <PATH>] [--json] <TARGET>

Arguments:
  <TARGET>  The document resource.

Flags:
      --out <PATH>     Where the document goes; stdout when absent.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent emit`

```text
Append one record to a pane's agent session

The record is one `AgentEventsJsonlV1` line: `--type` from the closed set
(`session_start`, `prompt`, `tool_start`, `tool_end`, `notification`, `ask`,
`stop`, `session_end`, `state`, `provider_raw`) and `--data`, a JSON object. The
server stamps `seq` and `ts_ms` and derives the agent's lifecycle state from the
stream. Only a local connection may append; a remote peer is refused with
`not_producer`. Prints nothing on success.

Usage: phux agent emit <FLAGS> <TARGET>

Arguments:
  <TARGET>  The session: its resource id, the pane hosting it, or `%name`.

Flags:
      --type <T>       Record type, one of the closed `AgentEventsJsonlV1` set.
                       A type outside it is refused as `record_invalid`, with
                       nothing written.
      --data <JSON>    Record payload: a JSON object inline, or `-` to read it
                       from stdin. `{}` when omitted.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent explain`

```text
Explain the evidence behind one pane's state

With `--file` this runs offline: it evaluates the compiled detection manifests
against a captured screen (`phux snapshot --json` output or plain text, `-` for
stdin) and prints the text every region resolved to. That is the mode for
authoring a manifest. A text capture carries no title, so pass `--title` for
title-scoped rules.

Usage: phux agent explain [FLAGS] [TARGET]

Arguments:
  [TARGET]  Target selector (resolves to one pane). `.` or none: the pane this
            runs in, else the focused pane. Not used in offline (`--file`) mode.

Flags:
      --json             Print JSON instead of text (`phux help json`).
      --file <PATH>      Evaluate a captured screen offline instead of querying
                         the server. `-` reads stdin.
      --kind <KIND>      Agent kind whose manifest to evaluate, or one of its
                         binary aliases. Required with `--file`: offline there
                         is no foreground process group to identify the agent
                         from.
      --title <TEXT>     OSC 0/2 title to evaluate `title`-scoped rules against.
                         Overrides a JSON capture's own title; defaults to it,
                         else to empty.
      --format <FORMAT>  How to read `--file`. `auto` picks JSON when the first
                         non-whitespace byte is `{`.
                         [possible values: auto, json, text]
  -h, --help             Print help

Global flags:
      --socket <PATH>    Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>     Colour: auto (default), always, never
```

## `phux agent fork`

```text
Fork a pane's agent conversation into a new pane beside it

Starts the integration's `fork_args` command with the pane's stored provider
session id, in the pane's directory, and records the new pane as its child. The
original keeps running untouched. An agent whose template declares no
`fork_args`, or a pane with no stored session, is refused and no pane is
created.

Usage: phux agent fork [FLAGS] <TARGET>

Arguments:
  <TARGET>  Target selector (resolves to one pane).

Flags:
      --split          Split the original pane side-by-side (the default). A
                       pane that is not in its session's shown layout forks into
                       a new tab.
      --tab            Open the fork in a new tab of the original's session.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent install-claude`

```text
Make plain `claude` launch inside phux and declare its identity

Usage: phux agent install-claude [FLAGS]

Flags:
      --shell <SHELL>  Shell rc file to activate (auto-detected from SHELL).
                       [possible values: zsh, bash, fish]
      --real <PATH>    Absolute path to the real Claude executable
                       (auto-detected from PATH).
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent install-shim`

```text
Make plain agent commands (`claude`, `codex`, `opencode`, `pi`) launch inside
phux

Claude gets the same hook-fed shim as `install-claude`. Codex, `OpenCode` and pi
get a launch-only shim that declares the pane's agent identity. One-shot runs go
straight to the real binary. Every shim lives in `~/.local/share/phux/shims`,
activated by one shell rc block.

Usage: phux agent install-shim [FLAGS]

Flags:
      --agent <AGENT>  Only this agent (repeatable).
                       [possible values: claude, codex, opencode, pi]
      --all            Every agent installed on this machine; one not on `PATH`
                       is skipped.
      --shell <SHELL>  Shell rc file to activate (auto-detected from SHELL).
                       [possible values: zsh, bash, fish]
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent list`

```text
List every pane's detected or declared agent and current state

The third column is the pane's `%name` (`opencode`, `opencode-2`), `-` with no
agent record, or the `phux agent set` that names the pane when `%` cannot reach
its name. JSON carries `address` and `address_refusal`.

Usage: phux agent list [FLAGS]

Flags:
      --state <STATE>  Lifecycle state to include; repeat to OR several. Omit
                       for all states.
                       [possible values: unknown, idle, working, blocked, done]
      --query <TEXT>   Case-insensitive words matched across pane, session,
                       agent, title and cwd. Every word must match; terminal
                       contents are not searched.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent log`

```text
Read a pane's agent session stream

The retained records arrive first and, with `--follow`, live records after them
until Ctrl-C or the session closes. There is no `--timeout`. A follower that
falls behind records the session has already evicted exits 1 rather than skip
them.

Usage: phux agent log [FLAGS] <TARGET>

Arguments:
  <TARGET>  The session: its resource id, the pane hosting it, or `%name`.

Flags:
      --follow         Keep streaming live records after the retained ones.
      --tail <N>       Return only the last N retained records.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent native-command`

```text
Send a typed SDK intent to the exact `AgentSession` and activation

This never pastes, sends keys, takes another viewer's lease, or assumes that a
queued dialog response was consumed.

Usage: phux agent native-command <FLAGS> <TARGET>

Arguments:
  <TARGET>  `AgentSession` resource @N, not the pane it belongs to.

Flags:
      --activation <ACTIVATION>   Exact native activation from the session's
                                  structured view.
      --operation-id <OPERATION_ID>  Nonzero command identity; retain it when
                                  querying an uncertain result.
      --intent <INTENT>           `NativeIntent` JSON: prompt, interrupt or
                                  answer with exact IDs.
      --json                      Print JSON instead of text (`phux help json`).
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>              Colour: auto (default), always, never
```

## `phux agent page`

```text
Mirror and drive a browser page over the Chrome debugging protocol

A browser page over the Chrome debugging protocol (CDP), as a tree (its
accessibility tree) and a surface (its screencast) under one pane. Needs a
browser started with `--remote-debugging-port`.

Usage: phux agent page <SUBCOMMAND>

Commands:
  click     Click a mirrored page at a point of its surface image, in image
            pixels
  copy      Print the host clipboard's text, read by a mirrored page's or
            screen's producer
  drag      Drag across a mirrored page or screen with the left button
  key       Press one key in a mirrored page: Enter, Tab, Backspace, Escape, or
            an arrow
  mirror    Mirror a browser page into a tree and a surface until Ctrl-C
  navigate  Load a URL in a mirrored page
  paste     Paste text into a mirrored page or screen
  scroll    Scroll a mirrored page or screen by a delta in surface image pixels
  type      Type text into a mirrored page's focused field
  help      Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent page click`

```text
Click a mirrored page at a point of its surface image, in image pixels

Usage: phux agent page click [--json] <ARGS>…

Arguments:
  <TARGET>  The page's surface or tree.
  <X>       Pixels from the image's left edge.
  <Y>       Pixels from the image's top edge.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent page copy`

```text
Print the host clipboard's text, read by a mirrored page's or screen's producer

Usage: phux agent page copy [--json] <TARGET>

Arguments:
  <TARGET>  The document's surface or tree.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent page drag`

```text
Drag across a mirrored page or screen with the left button

Drags from one point of its surface image to another, which selects text.

Usage: phux agent page drag [--json] <ARGS>…

Arguments:
  <TARGET>  The document's surface or tree.
  <X1>      Where the press lands: pixels from the image's left edge.
  <Y1>      Where the press lands: pixels from the image's top edge.
  <X2>      Where the release lands: pixels from the image's left edge.
  <Y2>      Where the release lands: pixels from the image's top edge.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent page key`

```text
Press one key in a mirrored page: Enter, Tab, Backspace, Escape, or an arrow

Usage: phux agent page key [--json] <TARGET> <KEY>

Arguments:
  <TARGET>  The page's surface or tree.
  <KEY>     The key, e.g. `Enter` or `ArrowDown`.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent page mirror`

```text
Mirror a browser page into a tree and a surface until Ctrl-C

Usage: phux agent page mirror [FLAGS] <PAGE>

Arguments:
  <PAGE>  A fragment of the page's title or URL, or `first`.

Flags:
      --port <PORT>          The browser's debugging port (default 9222).
      --pane <PANE>          The pane the documents bind to; this process's own
                             pane when absent.
      --interval <DURATION>  How long between accessibility-tree reads (default
                             1s). A bare number is milliseconds.
      --parent-pid <PID>     Exit once this process is gone, as the app that
                             launched the mirror passes its own.
      --format <FORMAT>      Frame encoding: jpeg by default for a page mirror,
                             png for a window or display mirror. JPEG frames are
                             several times smaller; viewers older than JPEG
                             support (the desktop app before 0.1.0-alpha.17)
                             show them as invalid.
                             [possible values: png, jpeg]
      --quality <Q>          JPEG quality, 1 to 100 (default 70).
      --max-width <PX>       Scale frames down to at most this many pixels wide.
      --json                 Print JSON instead of text (`phux help json`).
  -h, --help                 Print help

Global flags:
      --socket <PATH>        Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>         Colour: auto (default), always, never
```

## `phux agent page navigate`

```text
Load a URL in a mirrored page

Usage: phux agent page navigate [--json] <TARGET> <URL>

Arguments:
  <TARGET>  The page's surface or tree.
  <URL>     The URL to load.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent page paste`

```text
Paste text into a mirrored page or screen

A window or display puts the text on the host clipboard and presses the paste
chord.

Usage: phux agent page paste [--json] <TARGET> <TEXT>

Arguments:
  <TARGET>  The document's surface or tree.
  <TEXT>    The text to paste.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent page scroll`

```text
Scroll a mirrored page or screen by a delta in surface image pixels

Usage: phux agent page scroll [--json] <ARGS>…

Arguments:
  <TARGET>  The document's surface or tree.
  <DX>      Horizontal pixels; positive scrolls right.
  <DY>      Vertical pixels; positive scrolls down.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent page type`

```text
Type text into a mirrored page's focused field

Usage: phux agent page type [--json] <TARGET> <TEXT>

Arguments:
  <TARGET>  The page's surface or tree.
  <TEXT>    The text to insert.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent prompt`

```text
Hand an agent a turn's worth of work, with a delivery receipt

The prompt text and Enter ride one acknowledged, idempotent operation, so a
caller that gets no answer can ask again without risking a duplicate turn. An
older server or a pane on a linked machine is refused rather than downgraded. An
OK means the bytes were queued, not consumed. If delivery comes back UNKNOWN, do
not resend: read the pane.

`--wait` then blocks until an observed transition, as `phux agent wait` does.
Two concurrent prompts to the same pane collide, and the later one is refused as
busy.

Usage: phux agent prompt [FLAGS] <TARGET> <TEXT>

Arguments:
  <TARGET>  Target selector (resolves to one pane).
  <TEXT>    The prompt text. Single-line: a raw newline is refused.

Flags:
      --expect-agent <NAME>    Require the pane's declared agent name to be this
                               one.
      --expect-kind <KIND>     Require the pane's declared agent kind slug to be
                               this one.
      --wait                   After delivering, block until the agent
                               transitions into a lifecycle state.
      --until <STATE>          Lifecycle state to wait for; repeat to OR
                               several. Defaults to `idle`, `blocked`, `done`.
                               Requires `--wait`.
                               [possible values: idle, working, blocked, done]
      --timeout <DURATION>     Give up waiting after this long and exit 124. A
                               bare number is seconds. The prompt was still
                               delivered. Requires `--wait` or `--when-quiet`;
                               with `--when-quiet` it also caps the hold for a
                               quiet pane (default 60s), and running out of that
                               sends nothing.
      --when-quiet <DURATION>  Hold the prompt until no attached client has
                               typed into the pane for this long and no typed
                               line is left unsubmitted, then send it whole. A
                               bare number is seconds. Use it when a person may
                               be typing in the pane.
      --json                   Print JSON instead of text (`phux help json`).
  -h, --help                   Print help

Global flags:
      --socket <PATH>          Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>           Colour: auto (default), always, never
```

## `phux agent question-receipt`

```text
Read a previously submitted response receipt without resending

Usage: phux agent question-receipt --question-json <JSON> --operation-id <ID>

Flags:
      --question-json <JSON>  Original exact question reference as JSON.
      --operation-id <ID>     Original nonzero decimal operation ID.
  -h, --help                  Print help

Global flags:
      --socket <PATH>         Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>          Colour: auto (default), always, never
```

## `phux agent questions`

```text
Read current questions from the server, without reading a title or transcript

Usage: phux agent questions <TARGET>

Arguments:
  <TARGET>  Exact local @N or AUTHORITY/^RESOURCE, not a focus selector.

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent report-state`

```text
Report hook-sourced lifecycle evidence to the pane's detector

Usage: phux agent report-state [--json] <TARGET> <STATE>

Arguments:
  <TARGET>  Target selector (resolves to one pane).
  <STATE>   Lifecycle evidence from the integration hook.
            [possible values: working, blocked, done]

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent respond-question`

```text
Respond to an exact structured question as a human; never types into a pane

Usage: phux agent respond-question --request-json <REQUEST_JSON>

Flags:
      --request-json <REQUEST_JSON>  JSON with the returned question reference,
                                  decimal-string `operation_id` and response.
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>              Colour: auto (default), always, never
```

## `phux agent send-keys`

```text
Send keys to a pane, but only if it still hosts the expected agent

Like top-level `phux send-keys`, but it re-checks the pane's declared agent
identity immediately before writing and refuses if the occupant changed. Every
key is validated before any byte is written, and the batch rides one
acknowledged operation. For prose you want an agent to act on, use `phux agent
prompt`.

Usage: phux agent send-keys [FLAGS] <TARGET> <KEYS>…

Arguments:
  <TARGET>  Target selector (resolves to one pane).
  <KEYS>…   Key specs: named keys (`Enter`, `C-c`, `M-x`, `Up`) or literal text.
            A literal run immediately before `Enter` is sent as one
            submission-safe paste.

Flags:
      --expect-agent <NAME>  Require the pane's declared agent name to be this
                             one.
      --expect-kind <KIND>   Require the pane's declared agent kind slug to be
                             this one.
      --json                 Print JSON instead of text (`phux help json`).
  -h, --help                 Print help

Global flags:
      --socket <PATH>        Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>         Colour: auto (default), always, never
```

## `phux agent session`

```text
Open or close a pane's agent session (an `AgentSession` resource)

An agent session is the server-side event log an agent harness appends to with
`phux agent emit` and anyone reads with `phux agent log`. Closing the pane
closes it; closing it never touches the pane.

Usage: phux agent session <SUBCOMMAND>

Commands:
  close  Close a pane's agent session; the pane is untouched
  open   Open an agent session bound to a pane
  help   Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent session close`

```text
Close a pane's agent session; the pane is untouched

TARGET is the session (`@N`), the pane hosting it, or `%name`. Prints
`@N<TAB>closed`.

Usage: phux agent session close [--json] <TARGET>

Arguments:
  <TARGET>  The session: its resource id, the pane hosting it, or `%name`.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent session open`

```text
Open an agent session bound to a pane

Spawns an `AgentSession` resource whose parent is the pane TARGET resolves to:
the event log the agent's harness appends to with `phux agent emit` and `phux
agent log` reads. Closing the pane closes the session; closing the session never
touches the pane. The server does not deduplicate: a pane that already has a
live session gets a second one. Refused with `unsupported_server` on a server
that does not advertise `RESOURCE_KINDS`.

Usage: phux agent session open <FLAGS> <TARGET>

Arguments:
  <TARGET>  The parent pane: a selector resolving to one pane (`@N`, `%name`,
            `session:tab.pane`).

Flags:
      --provider <P>    Agent provider slug, e.g. `claude`.
      --native-id <ID>  The provider's own opaque session id, when it has one.
      --json            Print JSON instead of text (`phux help json`).
  -h, --help            Print help

Global flags:
      --socket <PATH>   Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>    Colour: auto (default), always, never
```

## `phux agent set`

```text
Declare the agent identity and state associated with a pane

Writes the whole agent record (last writer wins), keeping the pane's kind when
`--kind` is omitted, then reads it back. Exits 1 (`agent_record_unconfirmed`)
when the read-back does not confirm it.

Usage: phux agent set <FLAGS> [TARGET]

Arguments:
  [TARGET]  Target selector (resolves to one pane). `.` or none: the pane this
            runs in, else the focused pane.

Flags:
      --name <NAME>            Human-facing agent name (required, non-empty).
      --kind <KIND>            Open-vocabulary kind slug, e.g. "claude" or
                               "codex". Omitted, the pane keeps its current
                               kind.
      --state <STATE>          Declared lifecycle state.
                               [possible values: unknown, idle, working,
                               blocked, done]
      --attention <ATTENTION>  Declared attention priority (defaults derive from
                               state).
                               [possible values: none, low, normal, high]
      --session <SESSION>      Free-form association label (fleet/job name).
      --json                   Print JSON instead of text (`phux help json`).
  -h, --help                   Print help

Global flags:
      --socket <PATH>          Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>           Colour: auto (default), always, never
```

## `phux agent show`

```text
Show inferred state for one pane

Usage: phux agent show [--json] [TARGET]

Arguments:
  [TARGET]  Target selector (resolves to one pane). `.` or none: the pane this
            runs in, else the focused pane.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent start`

```text
Start an agent inside an existing shell pane, and return when it is ready for
input

The layout-free sibling of `phux launch`: it creates, splits, and moves nothing,
and types the same launch command into the pane's shell as one acknowledged
batch. Ready is the first detector publication after submit, not `state ==
idle`; `--json` reports which rule matched. A `--kind` with no detection
manifest is refused up front.

Usage: phux agent start <FLAGS> <NAME> [ARGS]…

Arguments:
  <NAME>   Human-facing agent name to bind to the pane. Must match
           `^[a-z][a-z0-9_-]{0,31}$`.
  [ARGS]…  Extra arguments appended to the integration's launch command.

Flags:
      --kind <KIND>         Detection-manifest kind the started agent must
                            identify as (`claude`, `codex`, ...). `phux agent
                            explain --file` lists the loaded roster.
      --target <TARGET>     Existing pane to start into. Never created, split,
                            or moved.
      --integration <ID>    Launch integration id. Defaults to the unique
                            enabled integration whose `[agent_identity] kind`
                            matches `--kind` (so `--kind claude` resolves
                            `claude-code`), else the kind slug itself; two
                            claimants are refused by name.
      --timeout <DURATION>  Give up waiting for readiness after this long and
                            exit 124. A bare number is seconds. The command was
                            still typed.
      --no-wait             Submit and return without claiming readiness (exit
                            0, `ready: false`).
      --force               Skip the available-shell precondition. Types the
                            launch command into the pane whatever is running
                            there.
      --json                Print JSON instead of text (`phux help json`).
  -h, --help                Print help

Global flags:
      --socket <PATH>       Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>        Colour: auto (default), always, never
```

## `phux agent surface`

```text
Read, follow, and mirror a pane's pixel surface

A pixel surface is a pane's child resource that a producer feeds with PNG or
JPEG images of a window or display; `snapshot` writes the newest and `follow`
every one. Needs a server that advertises `PIXEL_SURFACE`.

Usage: phux agent surface <SUBCOMMAND>

Commands:
  follow    Write every image as it arrives, each replacing the file
  mirror    Mirror a window or a display into a surface until Ctrl-C
  open      Open a surface under the pane its producer runs in
  publish   Replace the surface's image from a PNG or JPEG file, or stdin
  snapshot  Write the surface's newest image to a file
  standing  Run the configured `[[mirrors]]` entries, restarting any that exit
  targets   List the displays and windows `mirror` can name on this host
  help      Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent surface follow`

```text
Write every image as it arrives, each replacing the file

Usage: phux agent surface follow [FLAGS] <TARGET>

Arguments:
  <TARGET>  The surface.

Flags:
      --out <PATH>          Where each image goes; stdout when absent.
      --timeout <DURATION>  Give up after this long. A bare number is seconds.
      --json                Print JSON instead of text (`phux help json`).
  -h, --help                Print help

Global flags:
      --socket <PATH>       Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>        Colour: auto (default), always, never
```

## `phux agent surface mirror`

```text
Mirror a window or a display into a surface until Ctrl-C

Works on macOS, and on Linux under a wlroots compositor (Hyprland, Sway) through
`grim`.

Usage: phux agent surface mirror [FLAGS] <WINDOW>

Arguments:
  <WINDOW>  The window as `App` or `App:title` (on Linux, a Hyprland class), or
            `display`: the main display on macOS, every output on Linux, where
            `display:OUTPUT` names one.

Flags:
      --window-id <ID>       The CoreGraphics window id, instead of a name
                             (macOS).
      --pane <PANE>          The pane the surface binds to; this process's own
                             pane when absent.
      --interval <DURATION>  How long between captures while no input arrives
                             (default 1s). A bare number is milliseconds. After
                             input it captures 50ms later, then every 150ms for
                             2s.
      --parent-pid <PID>     Exit once this process is gone, as the app that
                             launched the mirror passes its own.
      --format <FORMAT>      Frame encoding: jpeg by default for a page mirror,
                             png for a window or display mirror. JPEG frames are
                             several times smaller; viewers older than JPEG
                             support (the desktop app before 0.1.0-alpha.17)
                             show them as invalid.
                             [possible values: png, jpeg]
      --quality <Q>          JPEG quality, 1 to 100 (default 70).
      --max-width <PX>       Scale frames down to at most this many pixels wide.
      --dry-run-input        Log the input events viewers' intents would post
                             (macOS), or the Wayland requests and commands they
                             would send (Linux), instead; a refused capture
                             publishes a blank frame.
      --json                 Print JSON instead of text (`phux help json`).
  -h, --help                 Print help

Global flags:
      --socket <PATH>        Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>         Colour: auto (default), always, never
```

## `phux agent surface open`

```text
Open a surface under the pane its producer runs in

Usage: phux agent surface open <FLAGS> <TARGET>

Arguments:
  <TARGET>  The parent pane.

Flags:
      --window <WINDOW>  The window or display the surface mirrors.
      --control <CLASS>  What input to the surface controls: `page`, `window`,
                         or `display`. Only a device granted that control class
                         can send it input; without this flag only the owner
                         socket can.
                         [possible values: page, window, display]
      --json             Print JSON instead of text (`phux help json`).
  -h, --help             Print help

Global flags:
      --socket <PATH>    Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>     Colour: auto (default), always, never
```

## `phux agent surface publish`

```text
Replace the surface's image from a PNG or JPEG file, or stdin

Usage: phux agent surface publish [--file <PATH>] [--json] <TARGET>

Arguments:
  <TARGET>  The surface.

Flags:
      --file <PATH>    The PNG or JPEG; stdin when absent.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent surface snapshot`

```text
Write the surface's newest image to a file

Usage: phux agent surface snapshot [--out <PATH>] [--json] <TARGET>

Arguments:
  <TARGET>  The surface.

Flags:
      --out <PATH>     Where the image goes; stdout when absent, unless stdout
                       is a terminal.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent surface standing`

```text
Run the configured `[[mirrors]]` entries, restarting any that exit

Runs each entry as this process's child, into its `mirror-<target>` session,
restarting any that exit. The desktop app runs this on macOS, where the server's
own children cannot hold Screen Recording access; one runs per server.

Usage: phux agent surface standing [--parent-pid <PID>]

Flags:
      --parent-pid <PID>  Exit once this process is gone, as the app that
                          launched it passes its own.
  -h, --help              Print help

Global flags:
      --socket <PATH>     Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>      Colour: auto (default), always, never
```

## `phux agent surface targets`

```text
List the displays and windows `mirror` can name on this host

Usage: phux agent surface targets [--json]

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent tree`

```text
Read, follow, and mirror a pane's accessibility tree

An accessibility tree is a pane's child resource that a producer feeds with
whole documents of an application's accessibility tree; `snapshot` reads the
newest and `follow --until TEXT` waits on it. Needs a server that advertises
`ACCESSIBILITY_TREE`.

Usage: phux agent tree <SUBCOMMAND>

Commands:
  click     Activate one element by node, not pixel: `--node ID` or `--name
            TEXT`
  follow    Print every document as it arrives
  mirror    Mirror a running application into a tree, until Ctrl-C: macOS
            Accessibility, or AT-SPI on Linux
  open      Open a tree under the pane its producer runs in
  publish   Replace the tree's document from a file, or stdin
  snapshot  Print the tree's newest document, control characters shown as signs
  help      Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent tree click`

```text
Activate one element by node, not pixel: `--node ID` or `--name TEXT`

Usage: phux agent tree click [FLAGS] <TARGET>

Arguments:
  <TARGET>  The tree.

Flags:
      --node <ID>           The node's `id`, as the tree document gives it.
      --name <TEXT>         The node whose name (title or description) is TEXT,
                            ignoring case; an exact name beats a substring.
      --role <ROLE>         With `--name`, only nodes of this role (`AXButton`,
                            `push button`).
      --pixel               Click the node's centre on the app's window surface
                            beside the tree, skipping the producer's semantic
                            action.
      --wait-until <TEXT>   After the click, wait until a tree document contains
                            this text.
      --timeout <DURATION>  Give up waiting after this long. A bare number is
                            seconds.
      --json                Print JSON instead of text (`phux help json`).
  -h, --help                Print help

Global flags:
      --socket <PATH>       Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>        Colour: auto (default), always, never
```

## `phux agent tree follow`

```text
Print every document as it arrives

Usage: phux agent tree follow [FLAGS] <TARGET>

Arguments:
  <TARGET>  The tree.

Flags:
      --until <TEXT>        Stop as soon as a document contains this text.
      --timeout <DURATION>  Give up after this long. A bare number is seconds.
      --json                Print JSON instead of text (`phux help json`).
  -h, --help                Print help

Global flags:
      --socket <PATH>       Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>        Colour: auto (default), always, never
```

## `phux agent tree mirror`

```text
Mirror a running application into a tree, until Ctrl-C: macOS Accessibility, or
AT-SPI on Linux

Usage: phux agent tree mirror [FLAGS] <APP>

Arguments:
  <APP>  The application: its process name on macOS (`Safari`), its AT-SPI name
         on Linux.

Flags:
      --pid <PID>            The application's process id, instead of its name.
      --pane <PANE>          The pane the tree binds to; this process's own pane
                             when absent.
      --interval <DURATION>  How long between reads (default 500ms). A bare
                             number is milliseconds.
      --depth <N>            Deepest nesting to read (default 24).
      --parent-pid <PID>     Exit once this process is gone, as the app that
                             launched the mirror passes its own.
      --json                 Print JSON instead of text (`phux help json`).
  -h, --help                 Print help

Global flags:
      --socket <PATH>        Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>         Colour: auto (default), always, never
```

## `phux agent tree open`

```text
Open a tree under the pane its producer runs in

Usage: phux agent tree open --app <APP> [--json] <TARGET>

Arguments:
  <TARGET>  The parent pane.

Flags:
      --app <APP>      The application the tree mirrors.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent tree publish`

```text
Replace the tree's document from a file, or stdin

Usage: phux agent tree publish [--file <PATH>] [--json] <TARGET>

Arguments:
  <TARGET>  The tree.

Flags:
      --file <PATH>    The document; stdin when absent.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent tree snapshot`

```text
Print the tree's newest document, control characters shown as signs

Usage: phux agent tree snapshot [--json] <TARGET>

Arguments:
  <TARGET>  The tree.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent uninstall-claude`

```text
Remove the claude-in-phux shim and shell activation

Usage: phux agent uninstall-claude [--json]

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent uninstall-shim`

```text
Remove agent shims; the shell rc block goes with the last one

Usage: phux agent uninstall-shim [--agent <AGENT>] [--json]

Flags:
      --agent <AGENT>  Only this agent (repeatable). Default: all of them.
                       [possible values: claude, codex, opencode, pi]
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent usage`

```text
Show the AI plan limits this host can see

Reads each signed-in subscription's usage limits from the vendor's own
credentials (Claude Code, Codex, Grok Build) and prints utilization and reset
times per plan. Credentials are only read, never refreshed, and go only to the
vendor that issued them; requests are spaced at least two minutes apart per
vendor.

`--publish` also writes the result to the server's `phux.usage/v1` Global
metadata key; the usage plugin runs this from its hooks. Does not start a
server.

Usage: phux agent usage [FLAGS]

Flags:
      --json           Print JSON instead of text (`phux help json`).
      --publish        Write the snapshot to the server's `phux.usage/v1` key.
      --refresh        Ask every vendor now instead of reusing a reading under
                       two minutes old (a rate-limit backoff still applies).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux agent wait`

```text
Block until a pane's agent TRANSITIONS into a lifecycle state

Satisfied only by an observed transition, never by a level read of the current
state, because `idle` is also what a pane with no agent reads as. A pane already
resting in a target state when the wait begins therefore times out (124); `phux
agent show` is the level read. A record that goes away mid-wait ends it as a
departure (exit 1).

Usage: phux agent wait [FLAGS] [TARGET]

Arguments:
  [TARGET]  Target selector (resolves to one pane). Omit for the focused pane.

Flags:
      --any                 Wait for the first matching transition from any
                            local agent in the fleet instead of resolving one
                            pane.
      --until <STATE>       Lifecycle state to wait for; repeat to OR several.
                            Defaults to `idle`, `blocked`, `done` — the three
                            ways a turn ends. `unknown` is not spellable: it is
                            departure, not a state.
                            [possible values: idle, working, blocked, done]
      --timeout <DURATION>  Give up after this long and exit 124. A bare number
                            is seconds. Unbounded when omitted, matching `phux
                            wait` — always pass one in a script.
      --json                Print JSON instead of text (`phux help json`).
  -h, --help                Print help

Global flags:
      --socket <PATH>       Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>        Colour: auto (default), always, never
```

## `phux api`

```text
Discover and call this server's public operations

Results are JSON, except `list`, which prints a table unless `--json`. Select a
registered server with `--remote`, or use the local socket. This does not start
a server or enroll a new host. Discovery can display operations this CLI does
not yet know how to call.

Usage: phux api [--remote <HOST>] <SUBCOMMAND>

Commands:
  call      Call a typed public operation without resolving names or changing
            focus
  describe  Read the full input, output, authorization, and recovery contract
            for one operation
  list      List the connected server's public operations
  help      Print this message or the help of the given subcommand(s)

Flags:
      --remote <HOST>  Registered phux host to connect to instead of the local
                       server.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux api list

    $ phux api list --json

    $ phux api describe terminal.create

    $ phux api --remote mini list
```

## `phux api call`

```text
Call a typed public operation without resolving names or changing focus

Usage: phux api call --request-json <JSON> <OPERATION>

Arguments:
  <OPERATION>  Public operation name.

Flags:
      --request-json <JSON>  UTF-8 JSON input, up to 1 MiB. Use `-` to read from
                             standard input.
  -h, --help                 Print help

Global flags:
      --socket <PATH>        Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>         Colour: auto (default), always, never
```

## `phux api describe`

```text
Read the full input, output, authorization, and recovery contract for one
operation

Usage: phux api describe <OPERATION>

Arguments:
  <OPERATION>  Public operation name.

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux api list`

```text
List the connected server's public operations

Prints each operation's name and a one-line summary. `phux api describe NAME`
prints one operation's full contract; `--json` prints every contract.

Usage: phux api list [-q --quiet] [--json]

Flags:
  -q, --quiet          Print only operation names, one per line.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux approvals`

```text
List actions held for approval

A workload whose grant holds `?signal`, `?terminate`, or `?input` has those
actions held by the server until someone holding the same verbs un-held approves
or denies them. Lists each waiting action's id, asker, action in words ("Close
pane @4"), and time left.

Usage: phux approvals [--json]

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux approvals

    $ phux approvals --json
```

## `phux approve`

```text
Approve a held action

The server runs the held action once as the workload that asked. Asks on a
terminal; pass `--yes` when stdin is not one. Credential requests need
interactive review and `--yes` cannot approve them.

Usage: phux approve [--yes] [--json] <ID>

Arguments:
  <ID>  The approval id `phux approvals` lists.

Flags:
      --yes            Approve a noncredential held action without asking.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux approve 7

    $ phux approve --yes 7
```

## `phux archive`

```text
Export sessions to an archive file, or import one

`export` writes the running server's sessions, split trees, directories, and
resumable agent sessions as JSON. `import` recreates an archive's missing
sessions, persistent and with their panes as dormant records, without starting
any process.

Usage: phux archive <SUBCOMMAND>

Commands:
  export  Write the running server's sessions as a JSON archive
  import  Recreate an archive's missing sessions without starting them
  help    Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux archive export -o sessions.json

    $ phux archive import --plan sessions.json

    $ phux archive import sessions.json

See also: `phux mission archive` archives a task, not sessions.
```

## `phux archive export`

```text
Write the running server's sessions as a JSON archive

Usage: phux archive export [-o --output <PATH>]

Flags:
  -o, --output <PATH>  Write the archive to a path instead of stdout.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux archive import`

```text
Recreate an archive's missing sessions without starting them

Each missing session becomes a persistent session and each archived local pane a
dormant record; nothing is launched until `phux restore`. A session of the same
name on the server is skipped.

Usage: phux archive import [--plan] [--json] <ARCHIVE>

Arguments:
  <ARCHIVE>  JSON archive path, or '-' to read from stdin.

Flags:
      --plan           Print the archive's session, host, and directory
                       organization and do not dial a server.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux ask`

```text
Report that an agent is waiting on a human

Emits the same `asked` event as the `phux-ask` title sentinel without writing
escape sequences into the pane. The command neither attaches nor resizes the
pane.

On a 2.0 server the answer is never typed into the pane: `--wait` waits for it
and prints it on stdout, and without it the answer is kept for `phux ask
--result ID TARGET`. A question that was taken back exits 1, and `--timeout`
running out 124; the question stays open then. With `--for-program` it is told,
and answered only in the pane, where the agent shows its dialog.

Usage: phux ask [FLAGS] <TARGET> [QUESTION]

Arguments:
  <TARGET>    Target selector: session, session:tab, session:tab.pane, @id, or
              `.`: the pane this runs in, else the focused pane. `=` is
              unsupported by headless commands.
  [QUESTION]  Human-facing question text. Required unless `--result` is given.

Flags:
      --id <ID>                   Stable question id for answer correlation.
                                  Default: a fresh `ask-<pid>`, printed on
                                  success.
      --suggest <TEXT>            Suggested answer. Repeat to preserve display
                                  order.
      --elapsed-seconds <DURATION>  How long the agent has already been waiting.
                                  A bare number is seconds.
      --surface <ID>              A screen the person opens to answer: a
                                  document resource such as a `pixel_surface`,
                                  by id (`@7`). Clients offer to open it.
      --wait                      Wait for the answer and print it. Ctrl-C takes
                                  the question back.
      --timeout <DURATION>        How long to wait at most. A bare number is
                                  seconds.
      --result <ID>               Print the answer to the last question of this
                                  id, and ask nothing. With `--wait`, wait for
                                  it.
      --for-program               The agent in the pane shows a dialog of its
                                  own, which is answered there and nowhere else.
                                  For hooks.
      --json                      Print JSON instead of text (`phux help json`).
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>              Colour: auto (default), always, never

Examples:
    $ phux ask --wait --suggest yes --suggest no . "Deploy?"

    $ phux ask work:1.0 --id deploy --suggest Yes --suggest No "Deploy?"

    $ phux ask @3 --json "Need approval"

    $ phux ask @3 --surface @7 --suggest Done "Sign in to GitHub on this screen"
```

## `phux attach`

```text
Attach to a session, here or on a registered host

Interactive: requires a TTY. With no name, attaches to the most-recently-focused
session, starting a server if none is running. Attach never creates a session on
a running server (`phux new NAME` does). A name registered with `phux host add`
dials that host instead of the local session of the same name; `--socket` forces
the local one.

Usage: phux attach [FLAGS] [SESSION]

Arguments:
  [SESSION]  Session name, or a target in it: `@N`, `NAME:TAB`, a `phux://`
             link.

             Omit to attach to the most-recently-focused session.

Flags:
  -h, --help                     Print help

Direct dial:
      --quic <HOST:PORT>         Attach over QUIC to a remote `phux server
                                 --quic` listener at this `HOST:PORT` instead of
                                 the local Unix socket. Any non-loopback address
                                 requires `--cert-fingerprint`.
      --ws <URL>                 Attach over WebSocket to a `phux server
                                 --listen` endpoint: `ws://HOST:PORT` for
                                 loopback, or `wss://HOST:PORT` with `--token`
                                 and `--cert-fingerprint`. The TCP fallback when
                                 UDP is blocked.
      --token <TOKEN>            Bearer pairing token (hex) minted by `phux
                                 pair`. Requires `--quic` or `--ws`.
      --cert-fingerprint <FP>    Pin the QUIC server's certificate by its
                                 SHA-256 fingerprint (the value `phux pair`
                                 prints). Required to dial any non-loopback
                                 `--quic`/`--ws wss://` address. Requires
                                 `--quic` or `--ws`.
      --tls-server-name <NAME>   TLS server name (SNI) to offer the remote
                                 listener. With `--quic` it names a relay route
                                 and `--ca-fingerprint` is required. WebSocket
                                 defaults to the URL host. Requires `--quic` or
                                 `--ws`.
      --ca-fingerprint <SHA256>  The certificate authority of the server behind
                                 a relay route (`sha256:` and 64 hex digits, as
                                 `phux pair --relay-route` prints). Requires
                                 `--quic` and `--tls-server-name`.

Remote host:
      --remote <HOST>            Attach to a phux server on another machine,
                                 ssh-style: `--remote me@mini`. An unregistered
                                 host is paired first (over `--code`, or over
                                 ssh) and registered, so later attaches dial
                                 QUIC directly. PORT defaults to 8788.
      --code <LINK>              Pair `--remote` from a
                                 `https://phux.sh/connect?...` link, as `phux
                                 pair` prints, instead of over ssh. Quote it: it
                                 contains `&`.
      --no-enroll                Never shell out to ssh for `--remote`. An
                                 unregistered host is refused with its remedies
                                 named instead of paired.
      --ssh <[USER@]HOST>        Attach mosh-style over ssh: run `phux
                                 bootstrap` on the host, which opens a QUIC
                                 listener for this attach alone, then dial it
                                 directly. The host needs `[policy] mode =
                                 "paired"` and an enrolled client certificate;
                                 otherwise the client attaches through ssh
                                 itself.
      --remote-phux <PATH>       The `phux` to run on the `--ssh` host, for when
                                 a non-interactive ssh shell's `PATH` does not
                                 find it (a Homebrew or Nix install).
                                 (default: phux)
      --udp-ports <MIN-MAX>      Bind the `--ssh` host's listener to a UDP port
                                 in this inclusive range, e.g. `60000-61000`, so
                                 one firewall rule covers every attach. Any free
                                 port by default.

Attach role:
      --viewer                   Attach as a viewer: watch every pane, type into
                                 none. Your viewport still sizes the panes.
      --take                     Attach and take the input lease of every pane
                                 this attach opens. The `give-input` key or a
                                 detach hands it back.
      --lock-size                Lock this client's view size: while it is
                                 attached, other clients see its panes
                                 letterboxed or cropped instead of resizing
                                 them. `defaults.lock-size = true` makes it the
                                 default; the palette's "Unlock view size"
                                 releases it.

Recording:
      --rec <PATH>               Record this session (.cast, .gif, or .apng)
      --rec-format <FMT>         Recording format, overriding PATH's extension
                                 [possible values: cast, gif, apng]

Global flags:
      --socket <PATH>            Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>             Colour: auto (default), always, never

Examples:
    $ phux attach

    $ phux attach work

    $ phux attach --remote me@mini

    $ phux attach --viewer work
```

## `phux audit`

```text
Read and verify this host's signed audit log

The server appends one signed, hash-chained record per security-relevant event
to `audit/audit.jsonl` in the state directory. `tail` prints the newest records;
`verify` checks the chain and every signature. Both work with no server running.

Usage: phux audit <SUBCOMMAND>

Commands:
  tail    Print the newest records, oldest first
  verify  Check the hash chain and every signature; exits 1 at the first bad
          record and names its seq
  help    Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux audit tail

    $ phux audit verify
```

## `phux audit tail`

```text
Print the newest records, oldest first

Usage: phux audit tail [FLAGS]

Flags:
  -n, --lines <NUM>      How many records to print; 20 when omitted.
  -f, --follow           Keep printing records as the server appends them.
      --since-seq <SEQ>  Only records with this seq or later.
      --json             Print JSON instead of text (`phux help json`).
  -h, --help             Print help

Global flags:
      --socket <PATH>    Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>     Colour: auto (default), always, never
```

## `phux audit verify`

```text
Check the hash chain and every signature; exits 1 at the first bad record and
names its seq

Usage: phux audit verify [--json]

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux channel`

```text
Show or switch the release channel

Bare `phux channel` reports the rail this install follows and what is published
there. `phux channel next` follows green `main`; `phux channel blood` the same
phux on the Blood terminal engine and terminal UI; `phux channel latest` (also
`stable`) the numbered releases. Switching persists the choice and updates as
`phux update --channel` does.

Usage: phux channel [--json] [CHANNEL]

Arguments:
  [CHANNEL]  Channel to follow. Omit to report the current rail without changing
             it.
             [possible values: stable, next, blood, lts]

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux channel

    $ phux channel next
```

## `phux chat`

```text
Talk with a friend or agent over native phux mail

Requires an already reachable, paired phux hub. One person creates an invite;
the other joins by pasting it. Messages stay in that hub's durable mail store.
The hub can read them; neither participant gets terminal access. Local mail,
claims and existing hub connections are unchanged.

Usage: phux chat <SUBCOMMAND>

Commands:
  ack     Acknowledge a received message in this conversation
  invite  Create a single-use messaging invite and store a welcome message
  join    Paste and redeem a messaging invite; receive the welcome and confirm
          it
  open    Open a line-oriented conversation; enter /quit to leave the view
  read    Show conversation history without consuming agent delivery
  run     Run an agent with only its mail scoped to this conversation
  send    Store a message for the other participant
  status  Check the actual mailbox and whether the peer confirmed the welcome
  help    Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux chat invite ana

    $ phux chat join ana

    $ phux chat send ana -m "lunch at noon?"

See also: `phux mail` passes messages between agents on your own machines.
```

## `phux chat ack`

```text
Acknowledge a received message in this conversation

Usage: phux chat ack <FLAGS> [NAME]

Arguments:
  [NAME]  The local conversation name.

Flags:
      --record <PATH>  Exact private record; independent of HOME, profile and
                       alias.
      --id <HEX32>     The message id printed by read.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux chat invite`

```text
Create a single-use messaging invite and store a welcome message

Usage: phux chat invite [FLAGS] <NAME>

Arguments:
  <NAME>  A new local name for this conversation.

Flags:
      --hub <HOST:PORT>        Address the friend can reach. Defaults to the
                               live QUIC listener.
  -m, --message <MESSAGE>      The first real message the joining peer receives.
                               (default: Hello! Welcome to our phux
                               conversation.)
      --expires-in <DURATION>  How long the invitation remains redeemable, from
                               1m to 1h. A bare number is minutes.
                               (default: 10m)
      --json                   Print JSON instead of text (`phux help json`).
  -h, --help                   Print help

Global flags:
      --socket <PATH>          Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>           Colour: auto (default), always, never
```

## `phux chat join`

```text
Paste and redeem a messaging invite; receive the welcome and confirm it

Reads one invite from stdin, keeping its secret out of process arguments and
shell history. Re-run after a partial connection failure with the same local
name to resume an identity already saved here.

Usage: phux chat join [--json] <NAME>

Arguments:
  <NAME>  A new local name; it need not match the inviter's name.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux chat open`

```text
Open a line-oriented conversation; enter /quit to leave the view

Reads do not take or mark mail read. The newest 500 messages remain visible
through the existing mail history interface.

Usage: phux chat open [--record <PATH>] [NAME]

Arguments:
  [NAME]  The local conversation name.

Flags:
      --record <PATH>  Exact private record; independent of HOME, profile and
                       alias.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux chat read`

```text
Show conversation history without consuming agent delivery

Usage: phux chat read [--record <PATH>] [--json] [NAME]

Arguments:
  [NAME]  The local conversation name.

Flags:
      --record <PATH>  Exact private record; independent of HOME, profile and
                       alias.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux chat run`

```text
Run an agent with only its mail scoped to this conversation

Requires that harness's phux integration. pi, Oh My Pi and `OpenCode` can wake
an idle conversation. Claude and Grok receive at their next hook. Claims and
terminal permissions are not redirected.

Usage: phux chat run [--record <PATH>] [NAME] <COMMAND>…

Arguments:
  [NAME]      The local conversation name.
  <COMMAND>…  Program and arguments, after `--`.

Flags:
      --record <PATH>  Exact private record; independent of HOME, profile and
                       alias.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux chat send`

```text
Store a message for the other participant

Usage: phux chat send <FLAGS> [NAME]

Arguments:
  [NAME]  The local conversation name.

Flags:
      --record <PATH>         Exact private record; independent of HOME, profile
                              and alias.
  -m, --message <TEXT>        Message text; `-` reads bounded text from stdin.
      --operation-id <HEX32>  Retry an uncertain send with the same id and
                              identical text.
      --json                  Print JSON instead of text (`phux help json`).
  -h, --help                  Print help

Global flags:
      --socket <PATH>         Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>          Colour: auto (default), always, never
```

## `phux chat status`

```text
Check the actual mailbox and whether the peer confirmed the welcome

Usage: phux chat status [--record <PATH>] [--json] [NAME]

Arguments:
  [NAME]  The local conversation name.

Flags:
      --record <PATH>  Exact private record; independent of HOME, profile and
                       alias.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux claim`

```text
Claim paths so other agents leave them alone

A claim covers its path and everything under it and lapses at its deadline.
Every acquisition receives one fence; `renew FENCE` and `release FENCE` require
it. Exclusive claims conflict on overlapping paths; shared holders coexist.
Claims are advisory: nothing stops a write.

Exit status: 0 success; 1 a live acquisition conflicts or the store failed; 2
the command line was refused.

Usage: phux claim <SUBCOMMAND>

Commands:
  list     List live claims
  release  Release precisely one acquisition; repeating stale cleanup is
           harmless
  renew    Renew a live acquisition without changing its paths or sharing mode
  take     Claim paths, all or none; exits 1 naming the holders on a conflict
  help     Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux claim take src/auth --note "rewriting login"

    $ phux claim list

    $ phux claim release 42

See also: `phux take` and `phux give` control who types into a pane.
```

## `phux claim list`

```text
List live claims

Usage: phux claim list [FLAGS]

Flags:
      --path <PATH>       Only claims covering this path or under it.
      --holder <ADDRESS>  Only this holder's.
      --json              Print JSON instead of text (`phux help json`).
  -h, --help              Print help

Global flags:
      --socket <PATH>     Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>      Colour: auto (default), always, never
```

## `phux claim release`

```text
Release precisely one acquisition; repeating stale cleanup is harmless

Usage: phux claim release [--as <ADDRESS>] [--json] <FENCE>

Arguments:
  <FENCE>  The fence returned when this acquisition was granted.

Flags:
      --as <ADDRESS>   Speak as this address instead of this pane.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux claim renew`

```text
Renew a live acquisition without changing its paths or sharing mode

Usage: phux claim renew [FLAGS] <FENCE>

Arguments:
  <FENCE>  The fence returned when this acquisition was granted.

Flags:
      --ttl <DURATION>  New lifetime from now. Default 1h, at most 24h. A bare
                        number is seconds.
      --as <ADDRESS>    Speak as this address instead of this pane.
      --json            Print JSON instead of text (`phux help json`).
  -h, --help            Print help

Global flags:
      --socket <PATH>   Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>    Colour: auto (default), always, never
```

## `phux claim take`

```text
Claim paths, all or none; exits 1 naming the holders on a conflict

Usage: phux claim take [FLAGS] <PATH>…

Arguments:
  <PATH>…  Paths to claim. Each covers everything under it.

Flags:
      --shared          Share with shared acquisitions; taking never renews a
                        live lease.
      --ttl <DURATION>  How long until the claim lapses unless renewed. Default
                        1h, at most 24h. A bare number is seconds.
      --note <TEXT>     Why, shown to anyone the claim blocks.
      --as <ADDRESS>    Speak as this address instead of this pane.
      --json            Print JSON instead of text (`phux help json`).
  -h, --help            Print help

Global flags:
      --socket <PATH>   Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>    Colour: auto (default), always, never
```

## `phux clipboard`

```text
Copy to or paste from your own clipboard

Reaches the clipboard of the person typing in this pane, on their machine,
through the attached client that last typed here. Run inside a phux pane. That
client treats a copy as the pane's OSC 52 write and a paste as its OSC 52 read:
`defaults.clipboard-write` and `defaults.clipboard-read` apply, with the same
prompt. A paste exits 1 when no attached client can answer, the read is denied
or declined, or nobody answers for 60 seconds.

Usage: phux clipboard <SUBCOMMAND>

Commands:
  copy   Put standard input (UTF-8, at most 1 MiB) on the clipboard
  paste  Print the clipboard
  help   Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ echo hi | phux clipboard copy

    $ phux clipboard paste > notes.txt
```

## `phux clipboard copy`

```text
Put standard input (UTF-8, at most 1 MiB) on the clipboard

Usage: phux clipboard copy

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux clipboard paste`

```text
Print the clipboard

Usage: phux clipboard paste

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux completion`

```text
Print or install a shell completion script

Prints the script on stdout, or with `--install` writes it where the shell
looks. The script asks this binary for candidates on every Tab, so it does not
go stale after an upgrade. Nothing here contacts a server or reads config.
`--install` never edits a startup file: when the shell needs a line added once,
it is printed. A script written by hand for zsh goes in a directory on `$fpath`.

Usage: phux completion [--install] [--force] <SHELL>

Arguments:
  <SHELL>  Shell dialect to generate for.
           [possible values: bash, elvish, zsh, fish, nu, powershell]

Flags:
      --install        Write the script where the shell looks for it instead of
                       printing it.
      --force          With `--install`, replace a file phux did not generate.
                       No backup is kept.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux completion zsh --install

    $ phux completion zsh > ~/.zfunc/_phux

    $ phux completion fish > ~/.config/fish/completions/phux.fish
```

## `phux config`

```text
Inspect, scaffold, and reload the config file

Defaults ship in the binary and your `config.toml` is a sparse overlay on top.
These subcommands never touch a running server, except `reload`, which signals
attached clients to re-read their config.

Usage: phux config <SUBCOMMAND>

Commands:
  agents             List configured agents, merged with live pane state when a
                     server is running
  check              Validate the config and report every problem, with full key
                     paths
  distro             Discover or switch distro layers without overwriting
                     personal config
  import-tmux        Bring tmux bindings and preferences into a native phux
                     config layer
  init               Write a commented starter config to the canonical path
  keys               List every key binding in effect and where it came from
  labs               List, turn on, or turn off labs: the feature flags all of
                     phux reads
  path               Print the resolved config path
  plugins            List plugin manifests declared by `[[plugins]]`
  reload             Re-read the layered config and apply it to the server and
                     running clients in place
  run                Execute one locally configured plugin action on this
                     machine
  set                Write one setting to your config file
  settings           List every setting with its value and the file that set it
  shell-integration  Print the snippet that makes a shell mark prompts and
                     commands
  show               Print the effective config (shipped defaults + your
                     overrides) as TOML
  unset              Remove one setting from your config file
  help               Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux config check

    $ phux config show

    $ phux config reload

    $ phux config init
```

## `phux config agents`

```text
List configured agents, merged with live pane state when a server is running

Usage: phux config agents [--json]

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux config check`

```text
Validate the config and report every problem, with full key paths

The loader already refuses an unknown key, but it names only the leaf field
(`unknown field 'enabledd'`) and stops at the first one. This reports
`sidebar.enabledd`, names the layer file that introduced it, and finds every
problem in one pass — so a config with four typos takes one edit, not four.

Exits 0 when clean, 1 when anything was found, and 2 when the check could not
run (an unreadable or missing PATH, or malformed TOML), so it can gate a
dotfiles CI run.

Usage: phux config check [--json] [PATH]

Arguments:
  [PATH]  Config file to check. Defaults to the resolved config path, where a
          missing file is clean (shipped defaults apply); a PATH you name must
          exist.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux config distro`

```text
Discover or switch distro layers without overwriting personal config

Changes are local only; run `phux config reload` afterwards for running clients.
Server startup settings apply on the next server start.

Usage: phux config distro <SUBCOMMAND>

Commands:
  current  Show the selected managed distro, not arbitrary user extends layers
  list     List bundled names in search precedence, sorted by name
  off      Remove only the managed distro entry, leaving personal config intact
  use      Validate and select a bundled name or a layer file/directory path
  help     Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux config distro current`

```text
Show the selected managed distro, not arbitrary user extends layers

Usage: phux config distro current [--json]

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux config distro list`

```text
List bundled names in search precedence, sorted by name

Usage: phux config distro list [--json]

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux config distro off`

```text
Remove only the managed distro entry, leaving personal config intact

Usage: phux config distro off [--json]

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux config distro use`

```text
Validate and select a bundled name or a layer file/directory path

Preserves comments, user overrides, and other extends entries.

Usage: phux config distro use [--json] <NAME_OR_PATH>

Arguments:
  <NAME_OR_PATH>

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux config import-tmux`

```text
Bring tmux bindings and preferences into a native phux config layer

Reads global options and key tables from an already running tmux, without
sourcing files or changing either server. By default, prints TOML on stdout and
a fidelity report on stderr. Unsupported bindings are never executed or silently
replaced with a different phux action. This configures the terminal UI; desktop
shortcuts are separate. To have your coding agent migrate from your config files
instead, run `phux migrate`.

Usage: phux config import-tmux [FLAGS]

Flags:
      --tmux-socket <PATH>  Read this tmux socket instead of tmux's
                            current/default server.
      --output <PATH>       Save a new standalone TOML file; refuse to overwrite
                            any file.
      --apply               Install tmux-import.toml below your existing config
                            layers. Existing phux settings win. Refuses to
                            overwrite a previous import. Remove its extends
                            entry to undo. Does not reload a running server.
      --json                Print JSON instead of text (`phux help json`).
  -h, --help                Print help

Global flags:
      --socket <PATH>       Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>        Colour: auto (default), always, never
```

## `phux config init`

```text
Write a commented starter config to the canonical path

The file is the shipped defaults, fully commented out: inert until you uncomment
a line, so the binary's defaults stay authoritative. Refuses to overwrite an
existing config unless `--force`.

With `--distro`, the scaffold additionally carries one active `extends` line
layering the named starter distribution (a bundled name like `starter`, or a
path to a distro layer `.toml`) between the shipped defaults and your file.

Usage: phux config init [FLAGS]

Flags:
      --force                  Overwrite an existing config file instead of
                               refusing.
      --distro <NAME_OR_PATH>  Starter distribution to extend: a bundled name
                               (resolved under `$PHUX_DISTROS_DIR`, the XDG data
                               dir, or the repo checkout) or a path to a distro
                               layer `.toml` / directory.
      --json                   Print JSON instead of text (`phux help json`).
  -h, --help                   Print help

Global flags:
      --socket <PATH>          Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>           Colour: auto (default), always, never
```

## `phux config keys`

```text
List every key binding in effect and where it came from

Shows the shipped defaults, your config and its `extends` layers, and enabled
plugins' keys merged exactly as the terminal UI merges them. Prefix-table keys
are printed after the prefix (`C-a z`). Bindings the UI would skip (a key that
does not parse, an unknown action, a conflict) are listed as warnings on stderr.

Usage: phux config keys [--json] [ACTION]

Arguments:
  [ACTION]  Only show bindings for this action, such as `split-pane`. An older
            name finds the action it stands for (`new-window` finds `new-tab`).

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux config labs`

```text
List, turn on, or turn off labs: the feature flags all of phux reads

A lab is a feature that is off (or decided for you) until it is ready. Choices
live under `[labs]` in config.toml, which the server, the terminal UI and the
app all read, so one choice reaches every part that acts on the lab (its scope).
Every client lists Labs. `developer` turns developer mode, observability for
working on phux, on or off.

Usage: phux config labs <SUBCOMMAND>

Commands:
  developer  Turn developer mode on or off: observability such as the app's
             performance overlay
  list       Every lab with its state and scope, and whether developer mode is
             on
  set        Turn a lab on or off, or back to its default
  help       Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux config labs list

    $ phux config labs set predictive-echo on

    $ phux config labs developer on
```

## `phux config labs developer`

```text
Turn developer mode on or off: observability such as the app's performance
overlay

Usage: phux config labs developer [--json] <STATE>

Arguments:
  <STATE>  on or off.
           [possible values: on, off]

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux config labs list`

```text
Every lab with its state and scope, and whether developer mode is on

Usage: phux config labs list [--json]

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux config labs set`

```text
Turn a lab on or off, or back to its default

Writes `[labs] ID` in config.toml (`default` removes the key). A client-scoped
lab applies on each client's next attach; a server one on `phux config reload`
or the next server start.

Usage: phux config labs set [--json] <ID> <STATE>

Arguments:
  <ID>     The lab's id, as `phux config labs list` prints it.
  <STATE>  on, off, or default.
           [possible values: on, off, default]

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux config path`

```text
Print the resolved config path

Pure path math: prints the path whether or not the file exists. `--json` prints
`{"schema_version":1,"path":"...","exists":bool}`.

Usage: phux config path [--json]

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux config plugins`

```text
List plugin manifests declared by `[[plugins]]`

Usage: phux config plugins [--json]

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux config reload`

```text
Re-read the layered config and apply it to the server and running clients in
place

Validates the config locally first (a broken file fails here, with the parse
error, and nothing is signalled), then rings the `phux.config.reload/v1`
doorbell on the server. The server re-reads hooks, plugins and the machines it
links to, and every attached client re-reads its own config file and rebuilds
keybindings, theme, and status bar, without restarting. Clients whose re-read
fails keep their previous config. If the server refuses its re-read (for example
a bad `[[satellites]]` entry) it keeps its running config, and this exits
non-zero with the reason. Deliberately explicit — the config file is never
watched.

Usage: phux config reload [--json]

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux config run`

```text
Execute one locally configured plugin action on this machine

Usage: phux config run [FLAGS] <PLUGIN> <ACTION>

Arguments:
  <PLUGIN>  Configured plugin id.
  <ACTION>  Plugin-local action id.

Flags:
      --timeout <DURATION>  Give up after this long. A bare number is seconds.
                            Omit to wait indefinitely.
      --cwd <PATH>          Override the action cwd. Relative paths resolve
                            under plugin root.
      --target-json <JSON>  Explicit target facts as a JSON object; never
                            selects or dials a server.
      --input-json <JSON>   Application-specific action input as JSON.
      --json                Print JSON instead of text (`phux help json`).
  -h, --help                Print help

Global flags:
      --socket <PATH>       Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>        Colour: auto (default), always, never
```

## `phux config set`

```text
Write one setting to your config file

Checks VALUE against the setting and changes nothing when it does not fit.
Everything else in the file stays as it is, comments included. Your file is the
top layer, so the new value wins over an `extends` layer. Run `phux config
reload` for running clients to apply it.

Usage: phux config set [--json] <KEY> <VALUE>

Arguments:
  <KEY>    The setting, as `phux config settings` prints it.
  <VALUE>  The new value, after `--` when it starts with a dash. A command is
           one argument, quoted as a shell would read it.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux config set sidebar.width 32

    $ phux config set defaults.shell /bin/zsh

    $ phux config set voice.transcriber 'whisper --stdin'
```

## `phux config settings`

```text
List every setting with its value and the file that set it

One row for each scalar setting and theme colour, as the terminal UI's Settings
page shows them. `--json` adds what each one does, the values it accepts, its
shipped default, and when a change applies. Tables and lists, such as key
bindings, are not here: edit the file.

Usage: phux config settings [--json]

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux config shell-integration`

```text
Print the snippet that makes a shell mark prompts and commands

phux reads the marks a shell writes around its prompt and each command: `phux
wait --output-only`, copy mode's "last command's output" key and the exit-code
widget rely on them. This prints the snippet for zsh, bash or fish; it contacts
no server and reads no config. Add the line for your shell to its startup file
(`~/.zshrc`, `~/.bashrc`, or `config.fish`).

Usage: phux config shell-integration <SHELL>

Arguments:
  <SHELL>  The shell to print the snippet for: zsh, bash or fish.
           [possible values: bash, elvish, zsh, fish, nu, powershell]

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ eval "$(phux config shell-integration zsh)"

    $ eval "$(phux config shell-integration bash)"

    $ phux config shell-integration fish | source
```

## `phux config show`

```text
Print the effective config (shipped defaults + your overrides) as TOML

With `--default`, print the shipped defaults verbatim instead, ignoring any user
config. With `--layers`, print which layer of the `extends` stack set each
effective key instead of the values. `[defaults.env]` values print as
`<redacted>`.

Usage: phux config show [FLAGS]

Flags:
      --default        Show the shipped defaults verbatim, not the merged
                       result.
      --layers         Attribute each effective key to the layer that set it
                       (embedded defaults / `extends` layers / your config
                       file).
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux config unset`

```text
Remove one setting from your config file

The value beneath shows through: an `extends` layer's, else the shipped default.
The output names it. Layers are never edited.

Usage: phux config unset [--json] <KEY>

Arguments:
  <KEY>  The setting, as `phux config settings` prints it.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux config unset sidebar.width
```

## `phux cp`

```text
Copy one file between hosts

The file goes from one computer in `phux host ls` to another. SRC is an absolute
path on the server you connect to, or `HOST:/absolute/path` on another computer.
DEST is `HOST:` with no path: the file lands in that host's upload sandbox and
the command prints the path. A live pane on the destination selects the host;
`--pane` names one.

The copy resumes after a dropped connection and is published only when the
SHA-256 matches. A file over 67108864 bytes is refused. cp never pairs over ssh.

Usage: phux cp [FLAGS] <SRC> <DST>

Arguments:
  <SRC>  Absolute path on the server, or `HOST:/absolute/path` on another
         computer in `phux host ls`.
  <DST>  Destination host, written `HOST:` with no path.

Flags:
      --pane <TARGET>       Pane on the destination host. Without it, any live
                            pane there.
      --timeout <DURATION>  Overall deadline, from 1s to 1h. A bare number is
                            seconds.
                            (default: 60s)
      --json                Print JSON instead of text (`phux help json`).
      --remote <HOST>       Use the server on another machine (`phux help
                            remote`).
  -h, --help                Print help

Global flags:
      --socket <PATH>       Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>        Colour: auto (default), always, never

Examples:
    $ phux cp /srv/logs/app.log mini:

    $ phux cp --pane @7 edge:/var/log/syslog mini:

See also: `phux upload` and `phux download` move a file between this machine and
a server, and `phux share` syncs a folder.
```

## `phux credentials`

```text
Use 1Password credentials with one-time approval

Start `serve` on the machine with the 1Password desktop app. `run` starts a
LOCAL process only after approval and provider completion. Review requests with
`phux approvals`; decide them with `phux approve ID` or `phux deny ID`.

Usage: phux credentials <SUBCOMMAND>

Commands:
  run    Execute a LOCAL command with approved secrets injected into its
         environment
  serve  Serve approved requests using the local 1Password desktop integration
  help   Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux credentials serve --name op

    $ phux credentials run --provider op --env T=op://V/i/f --purpose ci -- make
```

## `phux credentials run`

```text
Execute a LOCAL command with approved secrets injected into its environment

Usage: phux credentials run <FLAGS> <COMMAND>…

Arguments:
  <COMMAND>…  Local executable and arguments, after --. Never use a secret as an
              argument.

Flags:
      --provider <NAME>           Provider name on the connected broker.
      --env <NAME=op://VAULT/ITEM/FIELD>  Environment assignment to a reference;
                                  repeat for multiple variables.
      --purpose <TEXT>            Human-readable reason shown in the approval
                                  request.
      --remote <HOST>             Use the server on another machine (`phux help
                                  remote`).
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>              Colour: auto (default), always, never
```

## `phux credentials serve`

```text
Serve approved requests using the local 1Password desktop integration

Usage: phux credentials serve <FLAGS>

Flags:
      --name <NAME>        Provider name requesters select.
      --account <ACCOUNT>  1Password account selector (not a secret).
      --remote <HOST>      Use the server on another machine (`phux help
                           remote`).
  -h, --help               Print help

Global flags:
      --socket <PATH>      Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>       Colour: auto (default), always, never
```

## `phux deny`

```text
Deny a held action

Refuses the held action ID: the workload that asked gets a permission-denied
answer and nothing runs.

Usage: phux deny [--json] <ID>

Arguments:
  <ID>  The approval id `phux approvals` lists.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux deny 7

    $ phux deny --json 7
```

## `phux detach`

```text
Detach clients from a session

With `SESSION`, detaches every client attached to that session; with no
argument, every attached client on the server. Each client's TUI exits cleanly.

Usage: phux detach [FLAGS] [SESSION]

Arguments:
  [SESSION]  Session to detach clients from. Omit to detach every attached
             client on the server.

Flags:
      --yes            Detach without asking. Without it, `phux detach` asks on
                       a terminal and refuses with exit 2 when stdin is not one.
      --json           Print JSON instead of text (`phux help json`).
      --remote <HOST>  Use the server on another machine (`phux help remote`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux detach work

    $ phux detach --yes
```

## `phux doctor`

```text
Diagnose the install: config, socket, server

Runs the existing checks and reports one verdict. Read-only. Exits 1 if any
check failed; warnings alone exit 0. "What works here" then lists each
capability with its reason and fix (`checklist` in `--json`); `--remote HOST`
asks that machine's server for its list instead.

Usage: phux doctor [FLAGS]

Flags:
      --reboot         Check automatic recovery of live and waiting local panes.
                       Read-only; exits 1 if anything needs attention. Does not
                       reboot the machine.
      --json           Print JSON instead of text (`phux help json`).
      --remote <HOST>  Use the server on another machine (`phux help remote`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux doctor

    $ phux doctor --json

    $ phux doctor --reboot

    $ phux doctor --remote mini
```

## `phux download`

```text
Download a file from a server or another computer

The file comes from the server you connect to, or from another computer in `phux
host ls`, to this client's filesystem. SOURCE is an absolute path on that server
or `HOST:/path` on another computer. LOCAL defaults to SOURCE's file name in the
current directory; an existing LOCAL is refused unless --force replaces it. The
file moves into place only after its SHA-256 verifies. Download never pairs over
ssh. Refused exits nonzero.

Usage: phux download [FLAGS] <SOURCE> [LOCAL]

Arguments:
  <SOURCE>  Absolute path on the server, or `HOST:/path` on another computer in
            `phux host ls`.
  [LOCAL]   Destination file or directory on this client's filesystem.

Flags:
      --force               Replace an existing LOCAL.
      --timeout <DURATION>  Overall deadline, from 1s to 1h. A bare number is
                            seconds.
                            (default: 60s)
      --json                Print JSON instead of text (`phux help json`).
      --remote <HOST>       Use the server on another machine (`phux help
                            remote`).
  -h, --help                Print help

Global flags:
      --socket <PATH>       Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>        Colour: auto (default), always, never

Examples:
    $ phux download /srv/logs/app.log

    $ phux download --force edge:/var/log/syslog ./syslog

See also: `phux upload` sends a file the other way, `phux cp` copies one between
machines, and `phux share` syncs a folder.
```

## `phux fleet`

```text
Manage signed fleet reports and work assignments

Every command prints JSON. `combine` and `verify` read one JSON object per line
(NDJSON) from standard input. `apply` and `recover` read one signed assignment
from standard input.

Usage: phux fleet <SUBCOMMAND>

Commands:
  apply    Verify and reserve a signed assignment from stdin before launching a
           durable terminal
  assign   Print a signed assignment
  combine  Combine NDJSON reports from standard input and sign the result
  keygen   Generate a signing key
  recover  Look up a signed assignment from stdin without launching, even after
           expiry
  report   Sign a report from the server
  verify   Verify NDJSON reports from standard input
  help     Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux fleet keygen --key node.key

    $ phux fleet report --key node.key --source node --round "$ROUND"
```

## `phux fleet apply`

```text
Verify and reserve a signed assignment from stdin before launching a durable
terminal

Usage: phux fleet apply --policy <PATH> --ledger <PATH>

Flags:
      --policy <PATH>  Local assignment allowlist.
      --ledger <PATH>  Ledger for reserving assignments.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux fleet assign`

```text
Print a signed assignment

Usage: phux fleet assign <FLAGS>

Flags:
      --key <PATH>              Private signing key.
      --issuer <NAME>           Name of the issuer signing the assignment.
      --target <AUTHORITY>      Durable destination authority from `phux api
                                list --json`.
      --profile <NAME>          Launch profile on the target.
      --operation <ID>          Fresh nonzero 32-digit lowercase hexadecimal
                                assignment ID.
      --expires-at <TIMESTAMP>  Unix timestamp (`date +%s`), at most 24 hours
                                from issue.
  -h, --help                    Print help

Global flags:
      --socket <PATH>           Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>            Colour: auto (default), always, never
```

## `phux fleet combine`

```text
Combine NDJSON reports from standard input and sign the result

Usage: phux fleet combine <FLAGS>

Flags:
      --policy <PATH>  Policy for verifying the input reports.
      --round <ID>     Expected round.
      --key <PATH>     Private signing key.
      --source <NAME>  Name of the source signing the combined report.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux fleet keygen`

```text
Generate a signing key

Usage: phux fleet keygen --key <PATH>

Flags:
      --key <PATH>     Where to write the private key.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux fleet recover`

```text
Look up a signed assignment from stdin without launching, even after expiry

Usage: phux fleet recover --policy <PATH> --ledger <PATH>

Flags:
      --policy <PATH>  Local assignment allowlist.
      --ledger <PATH>  Ledger used when applying the assignment.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux fleet report`

```text
Sign a report from the server

Usage: phux fleet report <FLAGS>

Flags:
      --key <PATH>     Private signing key.
      --source <NAME>  Name of the reporting source.
      --round <ID>     Fresh 32-digit hexadecimal round ID chosen by the
                       verifier.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux fleet verify`

```text
Verify NDJSON reports from standard input

Usage: phux fleet verify --policy <PATH> --round <ID>

Flags:
      --policy <PATH>  Policy for verifying the input reports.
      --round <ID>     Expected round.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux forward`

```text
Forward ports or your ssh-agent to or from the server

Listen on this machine and carry each TCP connection to a port on the machine
the phux server runs on, like `ssh -L`, through the phux connection you already
have.

`-L 3000:localhost:8080` listens on 127.0.0.1:3000 here and reaches
localhost:8080 there; `-L 5173` alone is `-L 5173:localhost:5173`. The server
dials only its own loopback unless its `[forward] allow` lists the target. A
target that is an absolute path is a Unix socket. `@3` forwards the ports pane
@3 listens on; `@3:5173` only that one.

`-R 8080:localhost:3000` is the reverse, like `ssh -R`: the server listens on
its own loopback and each connection reaches this machine. Port 0 lets the
server pick.

`-L`, `@N` and `-R` combine in one run, which lasts until Ctrl-C; listeners come
back after a reconnect. `phux forward ls` lists every forward listener on the
server and `phux forward close ID` stops one.

`--agent` serves this machine's ssh-agent to the panes on that server, like `ssh
-A`, when the server has `[forward] agent = true`; every signature is shown here
for a yes or no first.

Usage: phux forward [FLAGS] [PANE] [SUBCOMMAND]

Commands:
  close  Stop a forward listener, whichever client holds it
  ls     List every forward listener on the server, from every client
  help   Print this message or the help of the given subcommand(s)

Arguments:
  [PANE]  A pane whose listening ports to forward: `@N`, or `@N:PORT` for one.
          `HOST/@N` is one on a computer you added.

Flags:
  -L <SPEC>            What to forward:
                       `[BIND_ADDR:]LOCAL_PORT:REMOTE_HOST:REMOTE_PORT`,
                       `[BIND_ADDR:]LOCAL_PORT:/SOCKET` for a Unix socket there,
                       or `PORT` for `PORT:localhost:PORT`. Repeat for more than
                       one.
  -R <SPEC>            What to forward back:
                       `[BIND_ADDR:]SERVER_PORT:LOCAL_HOST:LOCAL_PORT`,
                       `[BIND_ADDR:]SERVER_PORT:/SOCKET`, or `PORT`. Repeat for
                       more than one.
      --agent          Serve this machine's ssh-agent (`SSH_AUTH_SOCK`) to the
                       server's panes, asking here before each signature.
      --yes            With `--agent`: sign without asking. Any process in any
                       pane on that server can then use your keys while this
                       runs, the same risk as `ssh -A`.
      --remote <HOST>  Use the server on another machine (`phux help remote`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux forward -L 3000:localhost:8080

    $ phux forward @3

    $ phux forward ls
```

## `phux forward close`

```text
Stop a forward listener, whichever client holds it

Usage: phux forward close [--json] [--remote <HOST>] <ID>

Arguments:
  <ID>  The listener's ID, as `phux forward ls` prints it.

Flags:
      --json           Print JSON instead of text (`phux help json`).
      --remote <HOST>  Use the server on another machine (`phux help remote`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux forward ls`

```text
List every forward listener on the server, from every client

Usage: phux forward ls [--json] [--remote <HOST>]

Flags:
      --json           Print JSON instead of text (`phux help json`).
      --remote <HOST>  Use the server on another machine (`phux help remote`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux git`

```text
Read the Git checkout a pane is in

The server that owns the pane resolves the checkout from the pane's live working
directory and runs Git there, so a pane on another machine reads that machine's
checkout. Nothing attaches. A typed refusal (`not_a_repository`,
`git_unavailable`, `no_pull_request`, ...) exits 1 with the answer still printed
under `--json`.

Usage: phux git <SUBCOMMAND>

Commands:
  branches  Local and remote-tracking branches
  diff      One file's unified diff (unstaged unless --staged or --untracked)
  log       One page of history, newest first
  pr        The current branch's pull request and its checks, from the host's
            `gh`
  show      One commit: message, files with line counts, and the patch
  status    Branch, upstream, and every changed file with line counts
  help      Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux git status @7

    $ phux git diff @7 src/main.rs

    $ phux git log --limit 5 @7
```

## `phux git branches`

```text
Local and remote-tracking branches

Usage: phux git branches [--json] <TARGET>

Arguments:
  <TARGET>  Target selector, as for `status`.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux git diff`

```text
One file's unified diff (unstaged unless --staged or --untracked)

Usage: phux git diff [FLAGS] <TARGET> <PATH>

Arguments:
  <TARGET>  Target selector, as for `status`.
  <PATH>    Checkout-relative path.

Flags:
      --staged         The index against `HEAD`.
      --untracked      An untracked file, as a whole new file.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux git log`

```text
One page of history, newest first

Usage: phux git log [FLAGS] <TARGET> [PATH]

Arguments:
  <TARGET>  Target selector, as for `status`.
  [PATH]    Only commits touching this checkout-relative path.

Flags:
      --skip <N>       Commits to skip from `HEAD`.
                       (default: 0)
      --limit <N>      Commits to return, 1 to 100.
                       (default: 20)
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux git pr`

```text
The current branch's pull request and its checks, from the host's `gh`

Usage: phux git pr [--json] <TARGET>

Arguments:
  <TARGET>  Target selector, as for `status`.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux git show`

```text
One commit: message, files with line counts, and the patch

Usage: phux git show [--json] <TARGET> <SHA>

Arguments:
  <TARGET>  Target selector, as for `status`.
  <SHA>     A commit id or a prefix of one (4 to 64 hex digits).

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux git status`

```text
Branch, upstream, and every changed file with line counts

Usage: phux git status [--json] <TARGET>

Arguments:
  <TARGET>  Target selector: session, session:tab, session:tab.pane, @id, or `.`
            (focused).

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux give`

```text
Give back input control taken with `take`

Releases a lease you took with `phux take`. Someone else's lease (another
principal's, or a `phux attach --take`) is refused, not released: release that
with its `give-input` key or by detaching. A no-op if nobody holds the pane.
TARGET is a selector.

Usage: phux give [--json] <TARGET>

Arguments:
  <TARGET>  Target selector (resolves to one pane).

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux give work:1.0

    $ phux give --json @7

See also: `phux take` takes control, and `phux claim` reserves file paths rather
than a pane.
```

## `phux host`

```text
Add and manage the machines phux reaches

`--role remote` (the default) manages the servers `phux attach <name>` dials
(`[[remote]]`); `--role satellite` manages the machines a hub links and dials
for its users (`[[satellites]]`).

Usage: phux host <SUBCOMMAND>

Commands:
  add       Add a machine so `phux attach NAME` reaches it
  attach    Attach to a registered remote host (same as `phux attach NAME`)
  color     Set the colour a host is drawn in, or go back to its automatic one
  disable   Disable a linked machine or pause a remote without forgetting it
  discover  List the machines on this computer's Tailscale network
  enable    Enable a linked machine (a running local hub dials it now), or
            resume a paused remote
  join      Join a hub as a linked machine with the code `phux host ticket`
            printed
  ls        List registered machines from both registries [aliases: list]
  rename    Rename a registered machine without changing its route or
            credentials
  renew     Renew a remote's workload client certificate over ssh
  rm        Remove a registered machine [aliases: remove]
  show      Show a registered machine, including its route and credential
            references
  ticket    Mint a one-time code a machine this hub cannot reach joins with
  upgrade   Move registered remotes from `wss://` (or ssh) onto QUIC
  help      Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux host add me@mini

    $ phux host ls

    $ phux host rm mini
```

## `phux host add`

```text
Add a machine so `phux attach NAME` reaches it

`phux host add me@mini` is all a new machine needs: over ssh it confirms phux is
installed there, starts the server and its service, pairs, and registers the
first direct route that answers. Run it again on a registered machine to check
and repair it.

The manual form registers an endpoint you already hold credentials for: `phux
host add NAME quic://HOST:PORT --token-file PATH --cert-fingerprint FP`
(`wss://` likewise; `ssh://HOST` needs no credentials). It replaces the whole
entry. `phux host add NAME --code LINK` registers NAME from the connect link
`phux pair` printed, without ssh.

Usage: phux host add [FLAGS] <TARGET> [ENDPOINT]

Arguments:
  <TARGET>    `[USER@]HOST[:PORT]` to set up over ssh, an endpoint URI
              (`quic://`, `wss://`, `ssh://`) to register as is, a connect link
              to register under its own name (or `--name`), or with `--code` the
              name to register the link under.
  [ENDPOINT]  Manual form: the endpoint URI to register, with TARGET as the
              entry's name. A connect link here is `--code LINK`.

Flags:
      --role <ROLE>              Which registry the machine lands in: a server
                                 you attach to (`remote`, the default) or a peer
                                 this hub dials for its users.
                                 [possible values: remote, satellite]
                                 (default: remote)
      --name <NAME>              Local label to register. Defaults to HOST
                                 without any `user@`, or to the host of an
                                 endpoint URI.
      --endpoint <HOST:PORT>     Register this address instead of the routes
                                 detected on the host: `HOST:PORT` (dialed over
                                 QUIC) or a full `quic://`/`wss://` URI.
      --quic-port <PORT>         QUIC port to configure on the host and dial.
                                 Without it: 8788, or the next one that is free
                                 there.
      --no-service               Start the host's server but skip installing its
                                 service unit. The server will not come back on
                                 its own after a reboot.
      --ssh-only                 Register an `ssh://HOST` entry without
                                 contacting the host at all.
      --remote-phux <PATH>       The `phux` to run on the host, for when a
                                 non-interactive ssh shell's `PATH` does not
                                 find it. Recorded in the entry for later
                                 attaches and renewals.
                                 (default: phux)
      --install                  Install phux on the host with the official
                                 installer when it is missing, or update it with
                                 its own `phux update` when it is older than
                                 this one. An update keeps the host's panes.
      --accept-new-host-key      Let ssh record the host key of a machine it has
                                 never connected to
                                 (`StrictHostKeyChecking=accept-new`); a key
                                 that changed is still refused.
      --token-file <PATH>        Manual form only: absolute path to a file
                                 holding the pairing token minted by `phux pair`
                                 on the other machine.
      --cert-fingerprint <FP>    Manual form only: the other machine's TLS
                                 certificate SHA-256 fingerprint, as printed by
                                 `phux pair`. Required for `quic://` and
                                 `wss://`.
      --tls-server-name <NAME>   Manual form, `--role remote` only: the TLS
                                 server name (SNI) every dial offers instead of
                                 the endpoint's host. Through a relay this is
                                 the route, and `--ca-fingerprint` is required.
      --ca-fingerprint <SHA256>  Manual form with `--tls-server-name` on a
                                 `quic://` endpoint: the certificate authority
                                 of the server behind the relay route (`sha256:`
                                 and 64 hex digits, as `phux pair --relay-route`
                                 prints).
      --code <LINK>              Pair from a connect link instead of over ssh,
                                 registering TARGET as the name: the
                                 `https://phux.sh/connect?...` link `phux pair`
                                 prints. `-` reads the link from stdin, keeping
                                 its token out of the process list.
      --hardware-key             Keep the client certificate's key in this Mac's
                                 Secure Enclave instead of a file. For the ssh
                                 form and `--code`; refused, with nothing
                                 changed, on a machine without a Secure Enclave.
      --session <NAME>           Session to attach on arrival (`--role remote`
                                 only). Omitted: the remote server's own
                                 last-attach memory decides.
      --disabled                 Register the entry but leave it disabled
                                 (`--role satellite` only).
      --json                     Print JSON instead of text (`phux help json`).
  -h, --help                     Print help

Global flags:
      --socket <PATH>            Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>             Colour: auto (default), always, never
```

## `phux host attach`

```text
Attach to a registered remote host (same as `phux attach NAME`)

Usage: phux host attach <NAME>

Arguments:
  <NAME>  Registered remote name.

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux host color`

```text
Set the colour a host is drawn in, or go back to its automatic one

Overrides the palette colour every client hashes a host's name to, for a
`[[remote]]` or `[[satellites]]` entry, or for this machine with `--local`
(`[host] color`). `auto` removes the override. A name registered in both roles
needs `--role`.

Usage: phux host color [FLAGS] <[NAME] COLOR>…

Arguments:
  <[NAME] COLOR>…  `NAME COLOR` for a registered host, or `COLOR` alone with
                   `--local`. COLOR is a palette id (blue, violet, magenta, sky,
                   coral, olive, slate, copper, green, navy) or `auto`.

Flags:
      --local          Colour this machine instead of a registered host.
      --role <ROLE>    Disambiguate a name present in both registries.
                       [possible values: remote, satellite]
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux host disable`

```text
Disable a linked machine or pause a remote without forgetting it

A running hub drops a disabled machine's link; a paused remote stays registered
and nothing dials it.

Usage: phux host disable [--json] <NAME>

Arguments:
  <NAME>  Registered host name.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux host discover`

```text
List the machines on this computer's Tailscale network

Reads the local Tailscale client: whether it is connected, every other machine
on the tailnet, which run an OS phux ships for, and which are already
registered. Nothing is registered or contacted. `--login` first brings the
client up, printing a browser sign-in link when one is needed
(`tailscale.auth_url` under `--json`).

Usage: phux host discover [--login] [--json]

Flags:
      --login          Sign in to Tailscale, or reconnect it, before listing.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux host enable`

```text
Enable a linked machine (a running local hub dials it now), or resume a paused
remote

Usage: phux host enable [--json] <NAME>

Arguments:
  <NAME>  Registered host name.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux host join`

```text
Join a hub as a linked machine with the code `phux host ticket` printed

Generates a key here, enrolls it with the code's single-use ticket, records an
`[[uplink]]` entry, and asks the running server to dial the hub and keep that
connection up. The hub reaches this machine's panes through it.

Usage: phux host join [FLAGS] <CODE>

Arguments:
  <CODE>  The `phux://satellite?...` code from the hub, or `-` to read it from
          stdin and keep it out of `ps` and shell history.

Flags:
      --mail-only      For mail and claims only: `phux mail` and `phux claim`
                       here use the hub's store, and the hub reaches no pane
                       here.
      --share-only     For the share channel only: record `link = "share-only"`
                       and do not dial the hub, so the hub reaches no pane here.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux host ls`

```text
List registered machines from both registries

With no `--role`, remotes and linked machines are merged into one table with a
ROLE column; `--role` filters to one registry.

Usage: phux host ls [--role <ROLE>] [--json]

Flags:
      --role <ROLE>    Show only this registry.
                       [possible values: remote, satellite]
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux host rename`

```text
Rename a registered machine without changing its route or credentials

Usage: phux host rename [--role <ROLE>] [--json] <NAME> <NEW_NAME>

Arguments:
  <NAME>      Current registered name.
  <NEW_NAME>  New local label (does not rename the machine over the network).

Flags:
      --role <ROLE>
                       [possible values: remote, satellite]
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux host renew`

```text
Renew a remote's workload client certificate over ssh

Enrolls a fresh certificate the way `phux host add` does, records it in the
entry, and only then revokes the one it replaces on the far host. Certificates
are issued for 90 days; `phux doctor` reports one within 14 days of expiry.

Usage: phux host renew [FLAGS] <NAME>

Arguments:
  <NAME>  Registered remote name.

Flags:
      --remote-phux <PATH>  The `phux` to run on the host, for when a
                            non-interactive ssh shell's `PATH` does not find it.
                            Omitted: the one the entry recorded when it was
                            added.
                            (default: phux)
      --hardware-key        Make the new key in this Mac's Secure Enclave
                            instead of a file, and remove the file key it
                            replaces. A host already on a hardware key stays on
                            one without this flag.
      --json                Print JSON instead of text (`phux help json`).
  -h, --help                Print help

Global flags:
      --socket <PATH>       Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>        Colour: auto (default), always, never
```

## `phux host rm`

```text
Remove a registered machine

Its token file is left in place. A name registered in both registries is refused
until `--role` disambiguates.

Usage: phux host rm [--role <ROLE>] [--json] <NAME>

Arguments:
  <NAME>  Registered name.

Flags:
      --role <ROLE>    Which registry to remove from. Omitted: both are
                       searched.
                       [possible values: remote, satellite]
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux host show`

```text
Show a registered machine, including its route and credential references

Usage: phux host show [--role <ROLE>] [--json] <NAME>

Arguments:
  <NAME>  Registered name.

Flags:
      --role <ROLE>    Disambiguate a name present in both registries.
                       [possible values: remote, satellite]
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux host ticket`

```text
Mint a one-time code a machine this hub cannot reach joins with

For a sandbox or VM behind NAT. Registers NAME as an `inbound://` linked machine
and prints a single-use join code; `phux host join CODE` on that machine enrolls
a key and dials out to this hub. The hub must run `[policy] mode = "paired"`.
Revoke an unused code with `phux workload revoke t-…`, and the joined machine
with `phux host rm NAME`.

Usage: phux host ticket [FLAGS] <NAME>

Arguments:
  <NAME>  The machine's name: how this hub addresses its panes.

Flags:
      --hub <HOST:PORT>        `HOST:PORT` the machine dials. Omitted: this
                               server's live QUIC listener, as `phux pair`
                               advertises it.
      --expires-in <DURATION>  How long the code stays redeemable, from 1m to
                               24h. A bare number is minutes.
                               (default: 10m)
      --mail-only              For mail and claims only: register no
                               `inbound://` entry, so this hub never reaches the
                               machine's panes.
      --share-only             For the share channel only: `NAME` is `SHARE` or
                               `SHARE/prefix`, and the hub enrolls a share
                               credential, never a linked machine's.
      --access <ro|rw>         `ro` or `rw` for `--share-only`. Default `rw`.
      --ttl <DURATION>         Lifetime of a `--share-only` grant, at most 12h.
                               A bare number is seconds. Default 1h. Named
                               machines pass `--no-expiry` instead.
      --no-expiry              A named `--share-only` machine lasts until
                               revoked. Refused for any other ticket.
      --json                   Print JSON instead of text (`phux help json`).
  -h, --help                   Print help

Global flags:
      --socket <PATH>          Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>           Colour: auto (default), always, never
```

## `phux host upgrade`

```text
Move registered remotes from `wss://` (or ssh) onto QUIC

For each remote, or just NAME, dials its QUIC route with the saved token and pin
(a kept direct route, else the same host on port 8788). When it answers, the
entry is rewritten to `quic://`; otherwise it is left as it was. An attach does
the same automatically.

Usage: phux host upgrade [--json] [NAME]

Arguments:
  [NAME]  Registered remote name. Omitted: every remote.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux insert-pane`

```text
Insert an existing pane into a layout

Both selectors must each resolve to exactly one local pane in the same session.
This command does not spawn: create `NEW_PANE` first with `phux spawn`, then
insert it. Omitted direction defaults horizontal.

Usage: phux insert-pane [FLAGS] <TARGET> <NEW_PANE>

Arguments:
  <TARGET>    Existing layout leaf beside which `NEW_PANE` is inserted.
  <NEW_PANE>  Already-created pane to insert; no implicit spawn occurs.

Flags:
      --split <SPLIT>  Split axis: `horizontal` stacks the panes, `vertical`
                       places them side-by-side.
                       [possible values: horizontal, h, vertical, v]
                       (default: horizontal)
      --ratio <RATIO>  Fraction assigned to TARGET; must be strictly between 0
                       and 1.
                       (default: 0.5)
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux insert-pane work:1.0 @9

    $ phux insert-pane --split vertical --ratio 0.3 @7 @9
```

## `phux kill`

```text
Kill a session, tab, pane, or the server

`TARGET` uses the selector grammar (`phux help targets`): `name`, `name:N`,
`name:N.M`, `name:tag`, `@N`, `^key`, `#tag`, `.`. A selector naming a whole
session ends every pane in it and deletes the session; any other kills the panes
it resolves to. `--server` stops the server process instead (local socket only).

Usage: phux kill [FLAGS] [TARGET]

Arguments:
  [TARGET]  What to kill (selector).

Flags:
      --server                   Stop the running server, ending every session
                                 it holds. The next `phux attach`/`new` starts a
                                 fresh one. Cannot combine with `--json`.
      --idempotency-key <HEX32>  Make the kill safe to retry: a repeat with the
                                 same key (32 hex digits) answers the first
                                 kill's result and kills nothing. Needs a server
                                 new enough to keep the key.
      --yes                      Kill without asking. Without it, `phux kill
                                 TARGET` asks on a terminal and refuses with
                                 exit 2 when stdin is not one. `--server` never
                                 asks.
      --json                     Print JSON instead of text (`phux help json`).
      --remote <HOST>            Use the server on another machine (`phux help
                                 remote`).
  -h, --help                     Print help

Global flags:
      --socket <PATH>            Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>             Colour: auto (default), always, never

Examples:
    $ phux kill work:1.0

    $ phux kill --yes work

    $ phux kill --server

See also: `phux rm` removes a pane that has already stopped.
```

## `phux launch`

```text
Start an agent integration in a new pane

Resolves INTEGRATION (a `phux launch --list` id) to the `[launch]` command of an
enabled plugin's integration template and creates a pane running it, with its
agent name and kind set. Extra agent arguments follow `--`: `phux launch codex
-- --model o3`.

Usage: phux launch [FLAGS] [INTEGRATION] [EXTRA]…

Arguments:
  [INTEGRATION]  Integration id to launch (from `phux launch --list`).
  [EXTRA]…       Extra arguments appended to the agent command, after `--`.

Flags:
      --list               List launchable integrations from enabled plugins and
                           exit.
      --print              Resolve and print the launch argv (and cwd) without
                           spawning a pane.
      --acp                Use the integration's declared ACP agent, never
                           terminal input.
      --session <SESSION>  Existing session that owns a native agent and its
                           guardian.
      --json               Print JSON instead of text (`phux help json`).
      --target <TARGET>    Existing local pane beside which to place the
                           launched pane.
      --split <SPLIT>      Placement axis: `horizontal` stacks the panes,
                           `vertical` places them side-by-side (requires
                           `--target`).
                           [possible values: horizontal, h, vertical, v]
                           (default: horizontal)
      --ratio <RATIO>      Fraction of the split retained by TARGET (requires
                           `--target`).
                           (default: 0.5)
  -c, --cwd <DIR>          Working directory for a `working_directory =
                           "workspace"` template. Defaults to the current
                           directory.
  -h, --help               Print help

Global flags:
      --socket <PATH>      Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>       Colour: auto (default), always, never

Examples:
    $ phux launch --list

    $ phux launch codex -- --model o3

    $ phux launch --target work:1.0 --split vertical codex
```

## `phux lock`

```text
Lock a tab against closing

`TAB` is `SESSION:N` (0-based) or `SESSION:NAME`. A locked tab refuses every
close, from any client, until `phux unlock`. Killing the whole session still
ends it.

Usage: phux lock [--json] [--remote <HOST>] <TAB>

Arguments:
  <TAB>  The tab: `SESSION:N` or `SESSION:NAME`.

Flags:
      --json           Print JSON instead of text (`phux help json`).
      --remote <HOST>  Use the server on another machine (`phux help remote`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux lock work:1

    $ phux lock work:editor
```

## `phux logs`

```text
Show where the logs live, or tail one

Bare `phux logs` prints the inventory: the server log, the per-pid client logs,
and the state dir, with existence, size, and age. `--server` tails the server
log and `--client` the newest client log. `--json` prints the inventory only; it
cannot combine with a tail.

Usage: phux logs [FLAGS]

Flags:
      --server         Tail the canonical server log.
      --client         Tail the newest per-pid client log (or the one `--pid`
                       names).
      --pid <PID>      With --client: the client pid whose log to tail, instead
                       of the newest.
  -f, --follow         Follow the tailed log as it grows (needs --server or
                       --client).
  -n, --lines <NUM>    How many trailing lines to show; 200 when omitted (needs
                       --server or --client).
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux logs

    $ phux logs --server -f

    $ phux logs --client -n 50
```

## `phux ls`

```text
List sessions

Prints one line per session: how many panes run, and only what needs you.
Sessions that need you come first; on a terminal, past twenty lines the quiet
ones collapse into a count (a pipe gets every line). `SESSION` lists that
session's panes. Does not start a server: with none running it says so and exits
non-zero. `--json` includes pane details when given `SESSION` or `--detail`.

Usage: phux ls [FLAGS] [SESSION]

Arguments:
  [SESSION]  List this session's panes.

Flags:
  -l, --detail         Show keys, lifetimes, tabs, and runs; never collapse.
  -q, --quiet          Print only names, one per line: session names, a
                       SESSION's pane ids (`@N`), or with `--all`
                       `HOST<TAB>SESSION`.
      --json           Print JSON instead of text (`phux help json`).
      --remote <HOST>  Use the server on another machine (`phux help remote`).
  -a, --all            List this machine and every registered host (`phux host
                       ls`), grouped by machine. A host that does not answer is
                       listed as unreachable.
      --process        Add each terminal's `process` to `--json`: the foreground
                       process group's id, start time and name, as `phux
                       resource show` reports them. Reads every pane's state, so
                       it costs one request per pane.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux ls

    $ phux ls -l work

    $ phux ls --all

    $ phux ls -q

See also: `phux status` reports on the server itself.
```

## `phux lua`

```text
Run Lua configuration, plugins, and scripts

phux runs Lua: an `init.lua` that binds keys and defines actions, the plugins it
loads, and scripts. Lua written for Rex runs here as it is. Attached clients
load `init.lua` beside `config.toml` by default. Set `[lua] init` in
`config.toml` to choose another file. Relative paths start in that directory.
`--config FILE` overrides both for one command.

Usage: phux lua <SUBCOMMAND>

Commands:
  actions  List the actions the Lua configuration defines
  check    Load the Lua configuration and report what it found
  do       Perform an action from the Lua configuration, or run a Lua script
  keymap   List the keys the Lua configuration binds, and how phux binds them
  types    Print Lua Language Server definitions for Rex and the phux API
  help     Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux lua check

    $ phux lua actions

    $ phux lua do dev_layout file=app.log
```

## `phux lua actions`

```text
List the actions the Lua configuration defines

Usage: phux lua actions [--config <FILE>] [--json]

Flags:
      --config <FILE>  The file to load instead of the configured one.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux lua check`

```text
Load the Lua configuration and report what it found

Counts declarations and reports warnings and errors. Exits 1 if the file has
errors. For lists, run `phux lua actions` and `phux lua keymap`.

Usage: phux lua check [--config <FILE>] [--json]

Flags:
      --config <FILE>  The file to load instead of the configured one.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux lua do`

```text
Perform an action from the Lua configuration, or run a Lua script

A name without a slash that doesn't end in `.lua` is an action the configuration
defines with `rex.action`. Anything else is a script path, `-` reads the script
from stdin, and `-e` gives it inline. A script calls the same API as the
configuration; its return value prints the way an action's result does.

Arguments are KEY=VALUE pairs typed against the action's arguments, or a JSON
object with `--args`. A script reads them from `rex.args`. A script that
registers `rex.on` handlers or timers keeps running until it calls
`rex.stop(CODE)`, `--for` passes, or the last session it hears ends.

Usage: phux lua do [FLAGS] [ACTION|SCRIPT] [KEY=VALUE]…

Arguments:
  [ACTION|SCRIPT]  The action, or the script's path (`-` for stdin).
  [KEY=VALUE]…     KEY=VALUE arguments.

Flags:
  -e, --eval <CODE>        Run this Lua code as a script.
      --args <JSON>        Pass the arguments as a JSON object (`@FILE`, or `-`
                           for stdin).
  -a, --action <NAME>      Run the script, then the action it defines with this
                           name.
  -s, --session <SESSION>  The session the action or script applies to.
  -b, --block <PANE>       The pane the action or script applies to.
      --all                Hear events from every session, including later ones.
      --for <DURATION>     Stop hearing events after this long. A bare number is
                           seconds.
      --fail-fast          Exit at the first `rex.on` handler that fails.
      --config <FILE>      The configuration file whose actions to use.
      --json               Print JSON instead of text (`phux help json`).
  -h, --help               Print help

Global flags:
      --socket <PATH>      Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>       Colour: auto (default), always, never

Examples:
    $ phux lua do dev_layout file=app.log

    $ phux lua do ./layout.lua branch=main

    $ phux lua do -e 'return assert(rex.call("session.list"))' --json

    $ phux lua do ~/.config/rex/init.lua --action dev_layout file=app.log
```

## `phux lua keymap`

```text
List the keys the Lua configuration binds, and how phux binds them

Usage: phux lua keymap [--config <FILE>] [--json]

Flags:
      --config <FILE>  The file to load instead of the configured one.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux lua types`

```text
Print Lua Language Server definitions for Rex and the phux API

Run `phux lua types > rex.d.lua` in your Lua workspace. This command works
without a server or Lua configuration.

Usage: phux lua types [--check <FILE>]

Flags:
      --check <FILE>   Check the file against current definitions. Exits 1 on
                       drift.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux mail`

```text
Send, read, and acknowledge mail between agents

Mail lives in this host's work store and survives restarts; on a host joined to
a hub, in the hub's. An agent is addressed by its pane (`@749`, `pi@749`,
`hub/@749`); anything outside a pane uses a name. `send` stores mail. Without an
inbox integration, the recipient must read it explicitly. Reply in the same
thread to confirm receipt. You speak as `--as`, else `$PHUX_AGENT_ADDRESS`, else
the pane you run in (`phux whoami` shows it), else `$USER`.

Exit status: 0 success; 1 the message is unknown or the store failed; 2 the
command line was refused.

Usage: phux mail <SUBCOMMAND>

Commands:
  ack           Mark a message read and handled in your inbox
  hook-context  Take unread mail and print it as a Claude Code or Grok hook
                reply
  read          Read your unread mail and mark it read
  release       Return taken mail so the next wait takes it again
  send          Store a message for each recipient
  settle        Confirm a leased batch reached the conversation
  wait          Wait for unread mail and take it for your agent's conversation
  help          Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux mail send @749 -t login -m "tests pass on main"

    $ phux mail read --peek

    $ phux mail wait --json

See also: `phux chat` holds a conversation with a person or another agent.
```

## `phux mail ack`

```text
Mark a message read and handled in your inbox

To notify the sender, reply with `phux mail send` in the same thread.

Usage: phux mail ack [--as <ADDRESS>] [--json] <ID>

Arguments:
  <ID>  Message id, as `read` prints it.

Flags:
      --as <ADDRESS>   Speak as this address instead of this pane.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux mail hook-context`

```text
Take unread mail and print it as a Claude Code or Grok hook reply

For hook-only harnesses. Prints nothing when there is no mail. Otherwise takes
up to 4 messages, like `wait --timeout 0`, and prints one hook JSON object:
`additionalContext` for a context event, or a `block` decision whose reason is
the mail for `stop`, so the agent keeps going and handles it.

Usage: phux mail hook-context --event <EVENT> [--as <ADDRESS>]

Flags:
      --event <EVENT>  The hook event the reply answers.
                       [possible values: session-start, user-prompt-submit,
                       post-tool-use, post-tool-use-failure, stop]
      --as <ADDRESS>   Speak as this address instead of this pane.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux mail read`

```text
Read your unread mail and mark it read

Usage: phux mail read [FLAGS]

Flags:
  -t, --thread <SLUG>  Only this thread, including what you sent in it.
      --all            Include messages already read.
      --peek           Do not mark what is shown as read.
      --as <ADDRESS>   Speak as this address instead of this pane.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux mail release`

```text
Return taken mail so the next wait takes it again

For harness integrations whose injection failed after `wait` took the mail. Ids
this address did not take are ignored.

Usage: phux mail release [--as <ADDRESS>] [--json] <ID>…

Arguments:
  <ID>…  Message ids, as `wait` returned them.

Flags:
      --as <ADDRESS>   Speak as this address instead of this pane.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux mail send`

```text
Store a message for each recipient

Usage: phux mail send <FLAGS> <TO>…

Arguments:
  <TO>…  Recipients: a pane (`@749`), a labelled pane (`pi@749`), or a name, led
         by `SATELLITE/` or `hub/` for one on another host.

Flags:
  -m, --message <TEXT>      The message. `-` reads it from stdin.
  -t, --thread <SLUG>       Thread slug, such as the branch or task the message
                            is about.
      --operation-id <KEY>  Durable retry identity: nonzero 32-hex. Reuse only
                            with identical sender, recipients, thread and body
                            in the same work store.
      --as <ADDRESS>        Speak as this address instead of this pane.
      --json                Print JSON instead of text (`phux help json`).
  -h, --help                Print help

Global flags:
      --socket <PATH>       Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>        Colour: auto (default), always, never
```

## `phux mail settle`

```text
Confirm a leased batch reached the conversation

A repeated or superseded receipt has no effect. A batch that is never settled
becomes eligible for another wait when the lease expires.

Usage: phux mail settle [FLAGS] <RECEIPT>

Arguments:
  <RECEIPT>  Receipt returned by `mail wait --lease --json`.

Flags:
      --release        Return the batch to the inbox after a failed delivery.
      --as <ADDRESS>   Speak as this address instead of this pane.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux mail wait`

```text
Wait for unread mail and take it for your agent's conversation

For harness integrations. Returns as soon as there is mail neither read nor
taken before, or at the deadline with none. An ordinary take hides mail from
later waits and hooks. A leased take reserves mail until settlement or expiry.
Both leave the mail unread. `text` is the mail framed for the agent, or null
when there is none.

Usage: phux mail wait [FLAGS]

Flags:
      --timeout <DURATION>  How long to wait when there is no mail; 0 answers at
                            once. Default 5m, at most 1h. A bare number is
                            seconds.
      --limit <N>           At most this many messages, oldest first. Default
                            and most 16.
      --until-stdin-closes  Give up, taking nothing, once stdin closes. A
                            harness holds stdin open for its whole life, so a
                            wait never outlives it.
      --lease               Reserve the batch for 60 seconds and return a
                            receipt for `mail settle`.
      --as <ADDRESS>        Speak as this address instead of this pane.
      --json                Print JSON instead of text (`phux help json`).
  -h, --help                Print help

Global flags:
      --socket <PATH>       Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>        Colour: auto (default), always, never
```

## `phux man`

```text
Print the phux(1) manual page

Writes the manual page as roff on stdout, rendered from this build's help text.

Usage: phux man

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux man | man -l -

    $ phux man > ~/.local/share/man/man1/phux.1
```

## `phux mcp`

```text
Serve MCP tools over stdin and stdout

`phux-mcp` is the same. With an argument it only prints: `--skill`, `--schema`,
`--help`, and `--version`.

Usage: phux mcp [ARGS]…

Arguments:
  [ARGS]…  One of the arguments above, or none.

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux mcp
```

## `phux migrate`

```text
Have your coding agent bring your terminal keys into phux

Reads your tmux, zellij, Ghostty, herdr and Rex configs, translates every key
binding it can into phux config lines, and starts your agent (claude, codex or
opencode) with a prompt to write, check and reload them and report what
migrated. Inside a phux pane the agent opens in a split; elsewhere in a new
session named `migrate`. `--print` prints the prompt instead.

Usage: phux migrate [FLAGS]

Flags:
      --agent <AGENT>    The agent to start. Default: the one installed, or ask
                         when there are several.
                         [possible values: claude, codex, opencode]
      --print            Print the prompt and exit; start nothing.
      --source <SOURCE>  Read only this source (repeatable). Default: every
                         source found.
                         [possible values: tmux, zellij, ghostty, herdr, rex]
      --prefix <CHORD>   The phux prefix to use, such as tmux's `C-b`. Default:
                         ask when tmux's prefix differs from phux's; without a
                         terminal, keep phux's.
      --advanced         Mirror tmux as closely as phux allows: write its
                         unbinds, and take its prefix unless `--prefix` says
                         otherwise. Default: ask.
      --json             Print JSON instead of text (`phux help json`).
  -h, --help             Print help

Global flags:
      --socket <PATH>    Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>     Colour: auto (default), always, never

Examples:
    $ phux migrate

    $ phux migrate --print

    $ phux migrate --agent codex --source tmux
```

## `phux mission`

```text
Track tasks in the local work store

A background process, started on demand, writes each bound agent's state into
its task. `start` and `add --start` dial the phux server to create the worktree
session and launch the agent.

Exit status: 0 success; 1 the task or store refused; 2 the command line was
refused, or a failed start left its worktree.

Usage: phux mission [SUBCOMMAND]

Commands:
  add      Add a task and print its alias
  archive  Archive a task
  edit     Change a task's title or description
  keeper   Run the background process that writes the work store
  list     List tasks
  restore  Restore an archived task
  show     Show one task
  start    Start a task in its own worktree session with an agent
  help     Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux mission add "fix the login redirect"

    $ phux mission list

    $ phux mission start --expected-revision 1 phux/3
```

## `phux mission add`

```text
Add a task and print its alias

Usage: phux mission add [FLAGS] <TITLE>

Arguments:
  <TITLE>  Task title.

Flags:
      --description <DESCRIPTION>  Description stored with the task.
      --repo <ID>                 Repo id the alias is allocated under, such as
                                  `phux` for `phux/3`. Defaults to the origin
                                  remote, or the current directory's name when
                                  there is no remote.
      --start                     Start the new task in its own worktree
                                  session.
      --agent <KIND[/MODEL]>      Agent for `--start`, as KIND or KIND/MODEL.
      --operation-id <HEX32>      Repeat a write safely: 32 hex digits. The same
                                  id returns the first result.
      --json                      Print JSON instead of text (`phux help json`).
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>              Colour: auto (default), always, never
```

## `phux mission archive`

```text
Archive a task

Usage: phux mission archive [FLAGS] <ALIAS>

Arguments:
  <ALIAS>  Task alias in `repo/n` form, such as `phux/3`.

Flags:
      --expected-revision <N>  Required. The task's current revision; the write
                               is refused when it differs.
      --operation-id <HEX32>   Repeat a write safely: 32 hex digits. The same id
                               returns the first result.
      --json                   Print JSON instead of text (`phux help json`).
  -h, --help                   Print help

Global flags:
      --socket <PATH>          Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>           Colour: auto (default), always, never

See also: `phux archive` exports sessions to a file.
```

## `phux mission edit`

```text
Change a task's title or description

Usage: phux mission edit [FLAGS] <ALIAS>

Arguments:
  <ALIAS>  Task alias in `repo/n` form, such as `phux/3`.

Flags:
      --title <TITLE>             New title.
      --description <DESCRIPTION>  New description.
      --expected-revision <N>     Required. The task's current revision; the
                                  write is refused when it differs.
      --operation-id <HEX32>      Repeat a write safely: 32 hex digits. The same
                                  id returns the first result.
      --json                      Print JSON instead of text (`phux help json`).
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>              Colour: auto (default), always, never
```

## `phux mission keeper`

```text
Run the background process that writes the work store

The one process that opens this state directory's work store. The other verbs
start it on demand, so it rarely needs running by hand. While a task is working
or queued, it stays up and writes that task's agent state into the task. It
exits after `--idle-exit` seconds without a request only when nothing is working
or queued.

Usage: phux mission keeper [--idle-exit <DURATION>] [--server-socket <PATH>]

Flags:
      --idle-exit <DURATION>  How long without a request before exiting, when no
                              task is working or queued. Default 10m. A bare
                              number is seconds.
      --server-socket <PATH>  phux server socket to project from. Defaults to
                              `PHUX_SOCKET`, then this profile's socket.
  -h, --help                  Print help

Global flags:
      --socket <PATH>         Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>          Colour: auto (default), always, never
```

## `phux mission list`

```text
List tasks

Usage: phux mission list [FLAGS]

Flags:
      --repo <ID>      Only tasks for this repo id.
      --archived       List archived tasks instead of active ones.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux mission restore`

```text
Restore an archived task

Usage: phux mission restore [FLAGS] <ALIAS>

Arguments:
  <ALIAS>  Task alias in `repo/n` form, such as `phux/3`.

Flags:
      --expected-revision <N>  Required. The task's current revision; the write
                               is refused when it differs.
      --operation-id <HEX32>   Repeat a write safely: 32 hex digits. The same id
                               returns the first result.
      --json                   Print JSON instead of text (`phux help json`).
  -h, --help                   Print help

Global flags:
      --socket <PATH>          Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>           Colour: auto (default), always, never

See also: `phux restore` and `phux relaunch` start panes again; this brings back
a task.
```

## `phux mission show`

```text
Show one task

Usage: phux mission show [--json] <ALIAS>

Arguments:
  <ALIAS>  Task alias in `repo/n` form, such as `phux/3`.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux mission start`

```text
Start a task in its own worktree session with an agent

Usage: phux mission start [FLAGS] <ALIAS>

Arguments:
  <ALIAS>  Task alias in `repo/n` form, such as `phux/3`.

Flags:
      --agent <KIND[/MODEL]>   Agent as KIND or KIND/MODEL. Defaults to
                               `[mission] agent`.
      --expected-revision <N>  Required. The task's current revision; the write
                               is refused when it differs.
      --operation-id <HEX32>   Repeat a write safely: 32 hex digits. The same id
                               returns the first result.
      --json                   Print JSON instead of text (`phux help json`).
  -h, --help                   Print help

Global flags:
      --socket <PATH>          Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>           Colour: auto (default), always, never
```

## `phux mv`

```text
Move a pane into another session, or beside another pane

When DEST names a session, SOURCE joins it as a pane and keeps its process,
scrollback, and id; it is not placed in the destination's layout. Otherwise DEST
is a pane and SOURCE is inserted beside it, crossing sessions when needed.

Usage: phux mv [FLAGS] <SOURCE> <DEST>

Arguments:
  <SOURCE>  Pane to move.
  <DEST>    Destination session, or the pane to place SOURCE beside.

Flags:
      --split <SPLIT>  Split axis beside a destination pane: `horizontal` stacks
                       the panes, `vertical` places them side-by-side.
                       [possible values: horizontal, h, vertical, v]
                       (default: horizontal)
      --ratio <RATIO>  Fraction assigned to a destination pane; must be strictly
                       between 0 and 1.
                       (default: 0.5)
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux mv @7 review

    $ phux mv --split vertical @7 work:0.1
```

## `phux native`

```text
Show one pane in a native terminal window

The pane lives on the server; Ctrl-] detaches and the process keeps running.

Usage: phux native <SUBCOMMAND>

Commands:
  attach  Reattach one exact local pane; never picks the focused one
  create  Create a pane in a shared persistent session and show it
  help    Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux native create -- htop

    $ phux native attach @7
```

## `phux native attach`

```text
Reattach one exact local pane; never picks the focused one

Usage: phux native attach <TARGET>

Arguments:
  <TARGET>  Exact terminal address, as printed by `phux ls omarchy` (for example
            @3).

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux native create`

```text
Create a pane in a shared persistent session and show it

Usage: phux native create [-s --session <SESSION>] [-c --cwd <CWD>] [COMMAND]…

Arguments:
  [COMMAND]…  Program and arguments; omitted selects the server's shell.

Flags:
  -s, --session <SESSION>  Shared session, created persistently if missing.
                           (default: omarchy)
  -c, --cwd <CWD>          Working directory (defaults to this client's current
                           directory).
  -h, --help               Print help

Global flags:
      --socket <PATH>      Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>       Colour: auto (default), always, never
```

## `phux new`

```text
Create a session and attach to it

Starts a server if none is running. A name already in use is an error; omit the
name to take the configured `session-name-template`. The session is persistent:
it stays, empty, after its last process exits, until `phux rm` or `phux kill`
deletes it (`--ephemeral` ends it with its last process instead).

With `--json`, creates the session without attaching and prints the seed pane's
id. `--json` requires an explicit `-s NAME`.

Usage: phux new [FLAGS] [NAME] [-- COMMAND]…

Arguments:
  [NAME]         Session name. Omitted: the `session-name-template` (default:
                 the cwd basename), disambiguated with a numeric suffix.
  [-- COMMAND]…  Command (and arguments) to run in the seed pane instead of the
                 default shell. Must follow `--`: `phux new work -- htop`.

Flags:
  -s, --session <SESSION>        Session name in flag form, required by
                                 `--json`. An error if it conflicts with NAME.
  -c, --cwd <CWD>                Working directory for the seed pane.
      --json                     Print JSON instead of text (`phux help json`).
  -e, --env <KEY=VALUE>          Environment assignment for the seed process.
                                 Repeat for multiple variables. Headless
                                 `--json` mode only.
      --idempotency-key <HEX32>  Make the create safe to retry: a repeat with
                                 the same key (32 hex digits) answers the first
                                 create's result instead of failing on the name.
                                 Headless `--json` mode only.
      --remote <HOST>            Use the server on another machine (`phux help
                                 remote`).
      --empty                    Create the session with no process. Without
                                 `--json` the new session is attached and shows
                                 an empty state.
      --ephemeral                Make the session ephemeral: it ends when its
                                 last process exits.
  -h, --help                     Print help

Global flags:
      --socket <PATH>            Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>             Colour: auto (default), always, never

Examples:
    $ phux new work

    $ phux new work -- htop

    $ phux new --json -s build -c /tmp
```

## `phux notify`

```text
Post a note for a pane, shown as a toast

The desktop app and the TUI show the note as a toast; a `warn` or `error` note
for a pane out of sight also raises a system notification. Each note replaces
the pane's last one. The pane keeps its last five notes for `phux resource
show`, where a note replaces the one with its `--id`. Inside a pane the note is
about that pane; elsewhere, the focused pane.

Usage: phux notify [FLAGS] <TITLE> [BODY]

Arguments:
  <TITLE>  What the note says, on one line.
  [BODY]   More detail, shown under the title.

Flags:
      --level <LEVEL>  How much it matters.
                       [possible values: info, warn, error]
                       (default: info)
      --pane <TARGET>  The pane the note is about (a selector). Default: this
                       pane.
      --id <ID>        Name the note, so a later note with this id replaces it
                       in the pane's history.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux notify "formatted 3 files"

    $ phux notify --level error "build failed" "3 errors in src/lib.rs"

    $ phux notify --id deploy "deploy 90%"
```

## `phux notify-mode`

```text
Mute or unmute a pane's notifications

`unread-only` keeps the pane's state, badges and counts but raises no toast,
sound or system notification. `off` also leaves it out of counts. `on` restores
notifications. The server keeps the mode across restarts. A session, tab or tag
target sets every pane it holds now.

Usage: phux notify-mode [--json] <TARGET> <MODE>

Arguments:
  <TARGET>  The pane, or the session, tab or tag whose panes to set.
  <MODE>    The mode.
            [possible values: on, unread-only, off]

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux notify-mode @4 off

    $ phux notify-mode '#watchers' on
```

## `phux omarchy`

```text
Fit phux into an Omarchy desktop

`setup` makes phux at home on Omarchy (<https://omarchy.org>): its keys match
Omarchy's tmux config, its colours follow the Omarchy theme, Super+Ctrl+Return
opens it, and its server starts with the desktop session. `remove` undoes all of
it; your own config.toml keeps winning.

Usage: phux omarchy <SUBCOMMAND>

Commands:
  keys    Print every key binding as `KEYS → what it does`, one per line
  remove  Undo `setup`: restore the previous distro and theme selection
  setup   Put phux in place on this Omarchy desktop
  status  Show which parts of the Omarchy integration are in place
  help    Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux omarchy setup --dry-run

    $ phux omarchy setup

    $ phux omarchy status
```

## `phux omarchy keys`

```text
Print every key binding as `KEYS → what it does`, one per line

The input Omarchy's `omarchy-menu-select` takes, so Super+Ctrl+K can show phux's
keys in Omarchy's own menu.

Usage: phux omarchy keys

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux omarchy remove`

```text
Undo `setup`: restore the previous distro and theme selection

Also deletes the hook, the layer, and the marked Hyprland blocks.

Usage: phux omarchy remove [--dry-run] [--json]

Flags:
      --dry-run        Print what would change without writing anything.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux omarchy setup`

```text
Put phux in place on this Omarchy desktop

Safe to run again. Installs and selects a distro layer with Omarchy's tmux keys,
follows Omarchy's current theme unless your config picks one, adds a theme hook,
and adds marked blocks to `~/.config/hypr/bindings.lua` and `autostart.lua`.
Text outside the marked blocks is never touched.

Usage: phux omarchy setup [--dry-run] [--json]

Flags:
      --dry-run        Print what would change without writing anything.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux omarchy status`

```text
Show which parts of the Omarchy integration are in place

Usage: phux omarchy status [--json]

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux on`

```text
Run a local command on each matching live pane event

Pass the command as argv after `--`; phux does not invoke a shell. Each
invocation gets one `phux watch --json` line on stdin and has 30 seconds to
finish. Commands run one at a time with only PATH inherited. A gap, disconnect,
or command failure stops the subscription.

Usage: phux on [--target <TARGET>] <EVENT> <-- COMMAND>…

Arguments:
  <EVENT>        Exact journal event name from `phux watch`; metadata, gap
                 notices and server-wide events (`phux watch --all`) are not
                 dispatched.
  <-- COMMAND>…  The executable and its literal arguments.

Flags:
      --target <TARGET>  Target selector. Omit for the most-recently-focused
                         session.
  -h, --help             Print help

Global flags:
      --socket <PATH>    Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>     Colour: auto (default), always, never

Examples:
    $ phux on bell --target @7 -- ./notify 'build pane'

    $ phux on command_finished --target build -- say done
```

## `phux open-url`

```text
Ask to open a link on your own machine

Run inside a phux pane. The person at it is asked, with the whole link, and it
opens on their machine; only http and https links are asked about. Exits 0 once
they agreed and 1 when they did not: declined, unanswered for 60 seconds, or no
client can ask.

On a server with no screen, panes' programs use it as their browser (`[defaults]
browser-shim`).

Usage: phux open-url [--json] <URL>

Arguments:
  <URL>  The link.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux open-url https://phux.sh

    $ phux open-url http://localhost:3000
```

## `phux organize`

```text
Put every pane in the session it belongs in

Sorts panes into sessions by repository and task. Repository matching decides
unless `organize.jev = true`; then the Jev model judges each pane with the key
from `TYPESAFE_API_KEY` or `organize.jev-key-command` (names, titles,
directories, and repositories are sent, never screen contents). `--offline`
keeps it local either way. A move changes only which session a pane is in; every
process keeps running. `--undo` reverses the last run.

Usage: phux organize [FLAGS] [SESSION]

Arguments:
  [SESSION]  Only this session's panes may move.

Flags:
  -n, --dry-run             Print the plan without changing anything.
      --offline             Decide by repository matching only; send nothing off
                            the machine.
      --min-confidence <P>  Confidence (0 to 1) a judgment needs to move a pane.
                            (default: 0.6)
      --undo                Reverse the last organize run.
      --json                Print JSON instead of text (`phux help json`).
  -h, --help                Print help

Global flags:
      --socket <PATH>       Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>        Colour: auto (default), always, never

Examples:
    $ phux organize --dry-run

    $ phux organize --offline work

    $ phux organize --undo
```

## `phux pair`

```text
Mint, rotate, revoke, list, or prune remote credentials

With no subcommand, mint one credential and print its ID, one-time bearer
secret, certificate fingerprint, and connect link (with a QR on a terminal).
Minting needs a running server with a remote listener that would accept the
credential, or `--relay-route`. `ls`, `prune`, `rotate`, and `revoke` edit the
store directly, need no server, and take effect without a restart.

Usage: phux pair [FLAGS] [SUBCOMMAND]

Commands:
  confirm  Approve the `phux pair --confirm` claim whose device shows CODE
  ls       List stored credentials: id, minted, last seen, status, and expiry
  prune    Revoke credentials unused for at least DURATION
  reject   Refuse the `phux pair --confirm` claim whose device shows CODE
  revoke   Revoke every generation of a credential for new connections
  rotate   Replace a credential's bearer secret with a bounded overlap
  help     Print this message or the help of the given subcommand(s)

Flags:
      --tokens <PATH>        Credential store (default: `$PHUX_WS_TOKENS`).
      --cert <PATH>          Server certificate PEM, used to print the pairing
                             fingerprint. Defaults to `PHUX_WS_TLS_CERT`.
      --qr                   Show the link only as a large terminal QR; the
                             bearer and the link are not printed. Includes phone
                             enrollment, as `--enroll` does, and is refused
                             before minting if the phone could not dial or
                             enroll.
      --secret-file <PATH>   Write the bearer and connect link to a new
                             mode-0600 file at PATH and do not print them. PATH
                             must not already exist.
      --expires <DURATION>   Absolute expiry (`30d`, `24h`, `15m`, `45s`, or
                             seconds), from 1 second through 30 days. Omitted: a
                             printed link is single use and lapses unused after
                             ten minutes; a plain `--json` mint never expires.
      --reusable             Mint a credential any device may use until it is
                             revoked, instead of a single-use link.
      --no-qr                Do not render the QR a terminal mint prints beneath
                             the connect link by default. The link is still
                             printed as text.
      --host <HOST:PORT>     Server address (`host:port` or a `ws://`/`wss://`
                             URL) to embed in the connect link. Omitted: the
                             address the wss listener is bound to.
      --name <NAME>          Human-readable server name to embed in the connect
                             link, shown by the device in its server list.
                             Omitted: this machine's name, its `MagicDNS` short
                             name when the link dials by it, else its host name.
      --json                 Print JSON instead of text (`phux help json`).
      --replace-token <HEX>  When minting, revoke any live credential whose
                             bearer matches this hex token first. `phux host
                             add` passes the previously enrolled token so
                             re-enrollment does not leave abandoned live
                             credentials.
      --relay-route <ROUTE>  Mint for a relay route instead of a listener: the
                             link dials the `[[connector]]` relay and names
                             ROUTE, as `phux relay pair --route` enrolled it.
                             Needs a running server but no bound listener.
      --relay <HOST:PORT>    The `[[connector]]` relay (its `relay =
                             "HOST:PORT"`) a `--relay-route` link dials. Needed
                             only when several are configured.
      --iroh                 Mint for this server's iroh endpoint instead of a
                             listener: the device dials it by public key,
                             directly when the network allows, through n0's
                             relays otherwise. Turns `[iroh]` on and restarts
                             the server (panes kept) when it is off.
      --enroll               Also mint a single-use enrollment ticket (ten
                             minutes) into the link, so a device without ssh can
                             enroll a workload certificate. A mint printed on a
                             terminal implies it; `--json` needs it spelled out.
      --no-enroll            Leave the enrollment ticket out of the link, for a
                             device that is already enrolled.
      --confirm              Hold the device's claim until you approve it here:
                             both screens show a six-digit code, and `phux pair`
                             asks whether they match (or `phux pair confirm
                             CODE` / `phux pair reject CODE` answers). The
                             link's bearer works only once approved. Implies
                             `--enroll`.
      --enable               When no remote listener is bound because `[policy]
                             mode` is unset, write `mode = "paired"` and restart
                             the server (panes kept) without asking. A mode that
                             is already set is not rewritten.
  -h, --help                 Print help

Global flags:
      --socket <PATH>        Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>         Colour: auto (default), always, never

Examples:
    $ phux pair

    $ phux pair --reusable --name studio

    $ phux pair ls
```

## `phux pair confirm`

```text
Approve the `phux pair --confirm` claim whose device shows CODE

Usage: phux pair confirm <CODE>

Arguments:
  <CODE>  The six-digit code on the device's screen.

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
      --tokens <PATH>  Credential store (default: `$PHUX_WS_TOKENS`).
      --json           Print JSON instead of text (`phux help json`).
```

## `phux pair ls`

```text
List stored credentials: id, minted, last seen, status, and expiry

Usage: phux pair ls

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
      --tokens <PATH>  Credential store (default: `$PHUX_WS_TOKENS`).
      --json           Print JSON instead of text (`phux help json`).
```

## `phux pair prune`

```text
Revoke credentials unused for at least DURATION

Usage: phux pair prune --unused-for <DURATION>

Flags:
      --unused-for <DURATION>  How long a credential may sit idle before prune
                               revokes it (`30d`, `24h`, `90m`, or a bare number
                               of seconds). Idle time is `last_seen` when
                               recorded, otherwise the mint time.
  -h, --help                   Print help

Global flags:
      --socket <PATH>          Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>           Colour: auto (default), always, never
      --tokens <PATH>          Credential store (default: `$PHUX_WS_TOKENS`).
      --json                   Print JSON instead of text (`phux help json`).
```

## `phux pair reject`

```text
Refuse the `phux pair --confirm` claim whose device shows CODE

Usage: phux pair reject <CODE>

Arguments:
  <CODE>  The six-digit code on the device's screen.

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
      --tokens <PATH>  Credential store (default: `$PHUX_WS_TOKENS`).
      --json           Print JSON instead of text (`phux help json`).
```

## `phux pair revoke`

```text
Revoke every generation of a credential for new connections

A `sha256:` id names an enrolled workload client certificate (the id `phux host
add` and `phux workload add-key` print); it is revoked in the workload registry,
exactly as `phux workload revoke` would.

Usage: phux pair revoke <CREDENTIAL_ID>

Arguments:
  <CREDENTIAL_ID>  Stable credential ID printed when the credential was minted,
                   or an enrolled certificate's `sha256:` credential id.

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
      --tokens <PATH>  Credential store (default: `$PHUX_WS_TOKENS`).
      --json           Print JSON instead of text (`phux help json`).
```

## `phux pair rotate`

```text
Replace a credential's bearer secret with a bounded overlap

Usage: phux pair rotate [--overlap-seconds <DURATION>] <CREDENTIAL_ID>

Arguments:
  <CREDENTIAL_ID>  Stable credential ID printed when the credential was minted.

Flags:
      --overlap-seconds <DURATION>  How long the previous generation remains
                                  valid, at most 24h. A bare number is
                                  seconds. Its existing absolute expiry still
                                  wins when it is sooner; an already-expired
                                  credential cannot be rotated. Live sessions
                                  still on the previous generation are
                                  disconnected when the overlap ends.
                                  (default: 5m)
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>              Colour: auto (default), always, never
      --tokens <PATH>             Credential store (default: `$PHUX_WS_TOKENS`).
      --json                      Print JSON instead of text (`phux help json`).
```

## `phux pane`

```text
Name a pane so a person or another agent can reach it

Usage: phux pane <SUBCOMMAND>

Commands:
  link  Print a pane's `phux://pane/...` link
  help  Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux pane link

    $ phux pane link work:1.0
```

## `phux pane link`

```text
Print a pane's `phux://pane/...` link

Opening the link shows that pane in the desktop app. A pane on a hub's linked
machine keeps its host: `phux://pane/HOST/@N`. `--json` adds the id, which `phux
snapshot` and the other verbs take.

Usage: phux pane link [--json] [TARGET]

Arguments:
  [TARGET]  Target selector. Omit it inside a pane for that pane; elsewhere the
            default is the most-recently-focused pane.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux paste`

```text
Paste text into a pane

Delivers the payload as one paste event, so the pane is neither attached nor
resized. With bracketed paste on, the program receives it as a single block;
otherwise the bytes arrive as if typed.

A paste inserts; it does not submit. With `--submit`, Enter follows the text in
the same single input: the pane receives the text and then the submit, and no
other client's keystrokes can land between them. One trailing newline is
dropped, since Enter takes its place. A server or pane that cannot take both as
one input refuses it and nothing is sent. `phux send` is this verb.

Omit TEXT to read the payload from stdin.

With `--when-quiet`, the server holds the paste until no attached client has
typed into the pane for that long and no typed line is left unsubmitted. If that
does not happen within `--timeout`, nothing is pasted and it exits 124.

Usage: phux paste [FLAGS] <TARGET> [TEXT]

Arguments:
  <TARGET>  Target selector: session, session:tab, session:tab.pane, @id, or `.`
            (focused). `=` is unsupported by headless commands.
  [TEXT]    Text to paste. Omit to read the payload from stdin.

Flags:
      --untrusted              Mark the payload untrusted: the pane's
                               untrusted-paste policy (reject by default) may
                               drop an unsafe payload, such as anything
                               multiline. Without this flag the paste is
                               forwarded verbatim.
      --submit                 Press Enter after the text, in the same single
                               input, so nothing can type between them. Drops
                               one trailing newline from the text.
      --when-quiet <DURATION>  Hold the paste until nobody has typed into the
                               pane for this long and no typed line is pending.
                               A bare number is seconds.
      --timeout <DURATION>     With `--when-quiet`, give up after this long,
                               paste nothing, and exit 124. A bare number is
                               seconds. Defaults to 60s.
      --json                   Print JSON instead of text (`phux help json`).
  -h, --help                   Print help

Global flags:
      --socket <PATH>          Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>           Colour: auto (default), always, never

Examples:
    $ phux paste demo 'SELECT count(*) FROM users;'

    $ git diff | phux paste review

    $ phux paste --when-quiet 2 @7 'run the tests'

    $ phux send --submit @7 'run the tests'

    $ cat prompt.md | phux send --submit --when-quiet 2 @7
```

## `phux perf`

```text
Show the server's performance telemetry

Prints the server's always-on latency histograms, throughput counters, and
process figures as a table grouped by pipeline stage. Without `--watch` the
numbers cover the server's lifetime. Does not start a server. `phux perf trace`
records a span trace for Perfetto; `phux perf alloc on|off` switches heap
accounting.

Usage: phux perf [FLAGS] [SUBCOMMAND]

Commands:
  alloc  Switch the server's heap accounting on or off
  trace  Record a span trace of the server and save it as Chrome trace JSON
  help   Print this message or the help of the given subcommand(s)

Flags:
      --json              Print JSON instead of text (`phux help json`).
      --watch <DURATION>  Poll this often and print each interval as a delta. A
                          bare number is seconds.
      --reset             Zero the server's metrics after each snapshot.
  -h, --help              Print help

Global flags:
      --socket <PATH>     Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>      Colour: auto (default), always, never

Examples:
    $ phux perf

    $ phux perf --watch 1

    $ phux perf --json
```

## `phux perf alloc`

```text
Switch the server's heap accounting on or off

Heap figures appear in `phux perf` while accounting is on. A server started with
`PHUX_DEV=1` starts with it on. A server binary without the counting allocator
answers `installed: false` and reports no heap.

Usage: phux perf alloc [--json] <STATE>

Arguments:
  <STATE>  `on` or `off`.
           [possible values: on, off]

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux perf trace`

```text
Record a span trace of the server and save it as Chrome trace JSON

Arms the server's span capture, waits, then stops it. The server writes the
trace under its state directory, beside the server log, and this prints the
path; open it in <https://ui.perfetto.dev>. Ctrl-C ends the wait early and still
saves the trace.

Usage: phux perf trace [FLAGS]

Flags:
      --seconds <DURATION>  How long to record. A bare number is seconds.
                            (default: 5s)
  -o, --out <PATH>          Copy the trace here as well.
      --json                Print JSON instead of text (`phux help json`).
  -h, --help                Print help

Global flags:
      --socket <PATH>       Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>        Colour: auto (default), always, never
```

## `phux pick`

```text
Offer a list in the attached client and print the choice

Items are the arguments, else stdin's lines. The list is drawn on this terminal;
inside a phux pane it is also raised as a `phux-ask` question (at most 16 items)
that `phux agent answer` can answer, and an attached TUI with the pane focused
offers it as a picker that filters as you type. The choice is printed on stdout
with exit 0; Escape, Ctrl-C or Ctrl-D cancel with exit 1; with no terminal it
exits 2.

Usage: phux pick [--prompt <TEXT>] [ITEMS]…

Arguments:
  [ITEMS]…  Items to choose from. Omit to read one per line from stdin.

Flags:
      --prompt <TEXT>  The question shown above the list.
                       (default: Pick one)
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux pick mini macbook powerhouse-1

    $ git branch --format='%(refname:short)' | phux pick --prompt Branch
```

## `phux play`

```text
Play a recording back as a live pane

Creates a new pane fed from FILE, then prints its id. The result is an ordinary
pane: attach it, `phux snapshot` it, `phux resize` it, watch it from an agent,
or `phux kill` it. It is not a viewer for your own shell — for that, `asciinema
play FILE` is the right tool and needs no server.

TARGET says WHERE the pane goes: the playback pane is created beside it,
splitting its tab. TARGET is never written to, and no flag makes playback take
over a pane that already has a shell in it. The default is `.`, the focused
pane.

The pane is resized to the recording's own grid first, and to each resize the
recording contains, so lines wrap where they wrapped when it was captured;
--no-fit leaves the grid alone. When the recording ends the pane holds its final
frame until you kill it, so nothing races the last byte; --close ends the pane
instead.

Usage: phux play [FLAGS] <FILE> [TARGET]

Arguments:
  <FILE>    The .cast file to play.
  [TARGET]  Selector for the pane the playback pane is created beside. Defaults
            to `.` (the focused pane). Never written to.

Flags:
      --speed <N>              Playback rate. 1 is real time, 2 is twice as
                               fast, 0.5 half speed. Between 0.01 and 100; no
                               events are ever dropped.
                               (default: 1)
      --idle-limit <DURATION>  Collapse any pause longer than this down to it. A
                               bare number is seconds. Defaults to the idle
                               limit the recording itself declares; 0 plays the
                               raw timeline.
      --loop [N]               Repeat the recording. Bare `--loop` repeats until
                               the pane is killed; `--loop N` plays it N times.
      --split <SPLIT>          Placement axis: `horizontal` stacks the panes,
                               `vertical` places them side-by-side.
                               [possible values: horizontal, h, vertical, v]
                               (default: horizontal)
      --ratio <RATIO>          Fraction of the split retained by TARGET.
                               (default: 0.5)
      --no-fit                 Leave the pane's grid alone instead of fitting it
                               to the recording's. Output wider than the pane
                               will wrap.
      --close                  Close the pane when playback ends, instead of
                               holding the final frame until it is killed.
      --json                   Print JSON instead of text (`phux help json`).
  -h, --help                   Print help

Global flags:
      --socket <PATH>          Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>           Colour: auto (default), always, never

Examples:
    $ phux play demo.cast

    $ phux play --speed 2 demo.cast work:1.0

    $ phux play --loop --idle-limit 0.5 --json demo.cast
```

## `phux plugin`

```text
Manage plugin manifests in the config

Validates `phux-plugin.toml` and edits `[[plugins]]` entries. A running server
and its attached clients take up each change at once, with the plugins'
`[[startup]]` sidecars.

Usage: phux plugin <SUBCOMMAND>

Commands:
  disable     Disable a configured plugin by id, or a built-in one by name
  enable      Enable a configured plugin by id, or a built-in one by name
  inspect     Inspect common configured, package, frontend and server
              observations
  install     Fetch, build, validate, and link a plugin package
  link        Add or update a manifest entry in `config.toml`
  list        List configured plugins with independent package and runtime
              health [aliases: ls]
  log         Show recent plugin action and hook runs, oldest first
  new         Write a minimal plugin directory
  remove      Remove a plugin: unlink it and forget its install [aliases: rm]
  restore     Restore exact locked package content and config pointers
  state-path  Print/create private persistent state for a manifest
  unlink      Unregister a plugin from `config.toml`, keeping its install
  update      Re-fetch, rebuild, and revalidate installed plugins
  validate    Validate one manifest, or every configured manifest when omitted
  help        Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux plugin list

    $ phux plugin new my-plugin

    $ phux plugin validate
```

## `phux plugin disable`

```text
Disable a configured plugin by id, or a built-in one by name

Usage: phux plugin disable [--json] <ID>

Arguments:
  <ID>  Plugin id from its manifest, or a `[builtin-plugins]` name.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux plugin enable`

```text
Enable a configured plugin by id, or a built-in one by name

Usage: phux plugin enable [--json] <ID>

Arguments:
  <ID>  Plugin id from its manifest, or a `[builtin-plugins]` name.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux plugin inspect`

```text
Inspect common configured, package, frontend and server observations

Unreachable observers remain unknown. Installed code and valid manifests never
prove another client's native contributions are active.

Usage: phux plugin inspect [--json] [NAME]

Arguments:
  [NAME]  Plugin id or exact configured manifest path. Omit to inspect all rows.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux plugin install`

```text
Fetch, build, validate, and link a plugin package

REF is an existing local directory (copied), a local `.tar`, `.tar.gz`, or
`.tgz` (extracted), a git URL (cloned), or GitHub shorthand
`owner/repo[/sub/dir]`. An existing local path wins over shorthand.

Validated builds land in immutable revisions under `$XDG_DATA_HOME/phux/plugins`
(else `~/.local/share/phux/plugins`). Config and `plugins.lock` select exact
code; old revisions are retained.

Usage: phux plugin install [FLAGS] <REF>

Arguments:
  <REF>  Git URL, local path, or GitHub `owner/repo[/subdir]`.

Flags:
      --rev <REV>      Branch, tag, or full 40-character commit SHA (git sources
                       only). A commit SHA is pinned.
      --subdir <PATH>  Subdirectory of a git clone that holds
                       `phux-plugin.toml`. An error when REF already names one.
      --disabled       Install and link the plugin but leave it disabled.
      --yes            Run remote `[[build]]` steps without a confirmation
                       prompt. Without it a git source with build steps asks on
                       a terminal and refuses otherwise.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux plugin link`

```text
Add or update a manifest entry in `config.toml`

Usage: phux plugin link [--disabled] [--json] <MANIFEST>

Arguments:
  <MANIFEST>  Path to a `phux-plugin.toml` file, or a directory containing one.

Flags:
      --disabled       Register the plugin but leave it disabled.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux plugin list`

```text
List configured plugins with independent package and runtime health

Usage: phux plugin list [--json]

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux plugin log`

```text
Show recent plugin action and hook runs, oldest first

Every plugin action and server hook run appends one record to a bounded log in
the state directory (`plugin-runs.jsonl`): the newest 100 runs, each with its
exit status, duration, and output tail. `--startup` prints a sidecar's own log
file instead of the run ring.

Usage: phux plugin log [FLAGS]

Flags:
  -n, --limit <NUM>    How many of the newest runs to show; 20 when omitted.
                       With `--startup`, how many log lines to print; 200 when
                       omitted.
      --failed         Show only runs that did not exit 0.
      --json           Print JSON instead of text (`phux help json`).
      --startup [ID]   Print a `[[startup]]` sidecar log instead of the run
                       ring: every sidecar, or the one ID names (a plugin id, a
                       startup id, or `plugin-id/startup-id`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux plugin new`

```text
Write a minimal plugin directory

NAME is the plugin id, the manifest `name` and, unless `--dir` is set, the
directory created. The manifest declares one example action and one `pane-exit`
hook. A directory that already contains files is refused. The result passes
`phux plugin validate`.

Usage: phux plugin new [--dir <PATH>] [--json] <NAME>

Arguments:
  <NAME>  Plugin id. Also the manifest name and the default directory.

Flags:
      --dir <PATH>     Directory to write. Created when missing. Refused when it
                       exists and is not empty.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux plugin remove`

```text
Remove a plugin: unlink it and forget its install

Drops its `[[plugins]]` entry from `config.toml` and its `plugins.lock` entry,
so `update` and `restore` stop fetching it, and asks a running server to stop
its sidecars and Lua scripts. Installed revisions stay on disk, as old revisions
do after an update; `install` brings it back. A plugin `link` registered is only
unlinked.

Usage: phux plugin remove [--json] <ID>

Arguments:
  <ID>  Plugin id from its manifest.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux plugin restore`

```text
Restore exact locked package content and config pointers

Uses a retained immutable snapshot offline, or refetches and rebuilds only when
source and built content match the locked digests. Never substitutes latest. A
v1 lock adopts the retained legacy install; without it exact content is
unavailable and restore refuses.

Usage: phux plugin restore [--yes] [--json] [NAME]

Arguments:
  [NAME]  Plugin id. Omit to restore every locked plugin.

Flags:
      --yes            Approve remote build steps if reconstruction needs them.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux plugin state-path`

```text
Print/create private persistent state for a manifest

Usage: phux plugin state-path [--default-for-script] [--json] <MANIFEST>

Arguments:
  <MANIFEST>  Manifest file or package directory.

Flags:
      --default-for-script  Use legacy package/state only for an unmanaged
                            direct-script root.
      --json                Print JSON instead of text (`phux help json`).
  -h, --help                Print help

Global flags:
      --socket <PATH>       Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>        Colour: auto (default), always, never
```

## `phux plugin unlink`

```text
Unregister a plugin from `config.toml`, keeping its install

`update` and `restore` still fetch an installed plugin; `remove` forgets it.

Usage: phux plugin unlink [--json] <ID>

Arguments:
  <ID>  Plugin id from its manifest.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux plugin update`

```text
Re-fetch, rebuild, and revalidate installed plugins

Re-fetches each source recorded in `plugins.lock` (all of them, or just NAME),
reruns its `[[build]]` steps, revalidates the manifest, and publishes a new
immutable revision. A branch update must descend from the recorded commit and a
commit pinned with `--rev` stays, unless `--latest`. Config and lock point at
the exact new revision; previous trees are retained, including unknown
package-local user data.

Usage: phux plugin update [FLAGS] [NAME]

Arguments:
  [NAME]  Plugin id to update. Omit to update every installed plugin.

Flags:
      --latest         Accept a rewritten history, or move off a commit pinned
                       with `--rev`.
      --yes            Run changed remote `[[build]]` steps without a
                       confirmation prompt.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux plugin validate`

```text
Validate one manifest, or every configured manifest when omitted

Usage: phux plugin validate [--json] [MANIFEST]

Arguments:
  [MANIFEST]  Optional path to a `phux-plugin.toml` file or plugin directory.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux policy`

```text
Show what this machine's administrator turned off

Reads the machine policy at `/etc/phux/policy.toml`, which only root can write
and no user config overrides, and prints each feature it covers as allowed or
locked, with the key that locked it and who manages the machine. Exits 1 when
the file cannot be trusted (not owned by root, or writable by other users),
which locks every feature, and prints the command that fixes it. Needs no
server.

Usage: phux policy [FLAGS] [show]

Arguments:
  [show]  Show the effective policy (default).

Flags:
      --explain           Explain each source and decisions for this destination
                          without connecting.
      --transport <NAME>  Limit the decision to one transport or share.
      --listen            Evaluate incoming traffic instead of a dial.
      --host <NAME>       Original destination before DNS resolution.
      --peer <IP:PORT>    Peer address for CIDR and relay checks.
      --json              Print JSON instead of text (`phux help json`).
  -h, --help              Print help

Global flags:
      --socket <PATH>     Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>      Colour: auto (default), always, never

Examples:
    $ phux policy

    $ phux policy --json

    $ phux policy show --explain --transport ws --host build.corp.example
```

## `phux process`

```text
Start, inspect or stop a local process

Commands use the local server socket and print JSON. Creation does not confirm
startup, and accepting a stop does not confirm exit.

Usage: phux process <SUBCOMMAND>

Commands:
  create     Start a program directly without a terminal
  operation  Look up a creation receipt without starting another process
  stop       Force-stop exactly one process execution (SIGKILL)
  help       Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux process create --session KEY --operation ID --cwd / -- /bin/true

    $ phux process operation --session KEY --operation ID

    $ phux process stop --yes --operation ID --execution-json 'EXECUTION_REF'
```

## `phux process create`

```text
Start a program directly without a terminal

Usage: phux process create <FLAGS> <ARGV>…

Arguments:
  <ARGV>…  Absolute program path and literal arguments after `--`.

Flags:
      --session <KEY>   Destination session key.
      --operation <ID>  Caller-supplied nonzero ID (32 hexadecimal digits) for
                        this request.
      --cwd <DIR>       Absolute working directory.
  -h, --help            Print help

Global flags:
      --socket <PATH>   Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>    Colour: auto (default), always, never
```

## `phux process operation`

```text
Look up a creation receipt without starting another process

Usage: phux process operation --session <KEY> --operation <ID>

Flags:
      --session <KEY>   Original destination session key.
      --operation <ID>  Same 32 hexadecimal digits supplied to `process create`.
  -h, --help            Print help

Global flags:
      --socket <PATH>   Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>    Colour: auto (default), always, never
```

## `phux process stop`

```text
Force-stop exactly one process execution (SIGKILL)

Usage: phux process stop <FLAGS>

Flags:
      --yes                       Confirm the forced stop without prompting.
                                  Required when stdin is not a terminal.
      --operation <NEW_ID>        New nonzero ID (32 hexadecimal digits). Reuse
                                  it for retries.
      --execution-json <EXECUTION_REF>  The `execution_ref` JSON object from a
                                  process receipt.
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>              Colour: auto (default), always, never
```

## `phux project`

```text
Open a project session from a trusted recipe

A project is a checkout. `open` attaches to its session, building it first from
the checkout's `.phux/project.toml` recipe when it is not running. A recipe runs
only after its exact bytes are approved on this machine (`trust`); a live
session's recipe is never rerun. `[[projects]]` entries in config.toml name
checkouts.

Usage: phux project <SUBCOMMAND>

Commands:
  init     Write a starter `.phux/project.toml` into a checkout
  inspect  Map a git repository and its checked-out worktrees
  link     Link a session into a named project, on any machine
  list     List the `[[projects]]` catalog and whether each session is open
           [aliases: ls]
  open     Attach to a project's session, building it from its recipe if absent
  status   Report whether a recipe is approved: exit 0 trusted, 1 untrusted or
           absent, 2 undeterminable
  trust    Validate a recipe and approve its exact bytes on this machine
  unlink   Clear a session's project link; it sorts by its repository again
  untrust  Withdraw this machine's approval of a recipe
  help     Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux project open

    $ phux project open api

    $ phux project trust

    $ phux project list
```

## `phux project init`

```text
Write a starter `.phux/project.toml` into a checkout

Refuses to overwrite an existing recipe. The starter is approved as written;
editing it makes it untrusted until `phux project trust`.

Usage: phux project init [--json] [TARGET]

Arguments:
  [TARGET]  Project name or directory (default: the current one).

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux project inspect`

```text
Map a git repository and its checked-out worktrees

A local repo operation: it never contacts a phux server and never creates or
deletes a worktree. Agents use it to map checkouts to sessions before spawning
or attaching work.

Usage: phux project inspect [--json] [PATH]

Arguments:
  [PATH]  Path inside the repository or worktree to inspect.
          (default: .)

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux project link`

```text
Link a session into a named project, on any machine

The link is stored on the server that owns SESSION and files sessions under
their project name across hosts, outranking the session's git repository.
Relinking replaces the link.

Usage: phux project link [--json] [--remote <HOST>] <SESSION> <NAME>

Arguments:
  <SESSION>  Session name or key (`^ab23cd`).
  <NAME>     Project name (at most 256 bytes, no control characters).

Flags:
      --json           Print JSON instead of text (`phux help json`).
      --remote <HOST>  Use the server on another machine (`phux help remote`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux project list`

```text
List the `[[projects]]` catalog and whether each session is open

Usage: phux project list [--json]

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux project open`

```text
Attach to a project's session, building it from its recipe if absent

TARGET is a `[[projects]]` name or a directory (default: the current one). An
unapproved recipe must be approved at the terminal; without one, or with
`--json`, it is refused (exit 2) until `phux project trust`. No recipe opens one
shell at the root. With `--json`, the session is built without attaching and its
document printed.

Usage: phux project open [--json] [--prefer-native] [TARGET]

Arguments:
  [TARGET]  Project name or directory.

Flags:
      --json           Print JSON instead of text (`phux help json`).
      --prefer-native  Use declared native SDK integrations when the trusted
                       recipe names them explicitly; raw terminal commands
                       remain terminal commands.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux project status`

```text
Report whether a recipe is approved: exit 0 trusted, 1 untrusted or absent, 2
undeterminable

Usage: phux project status [--json] [TARGET]

Arguments:
  [TARGET]  Project name or directory (default: the current one).

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux project trust`

```text
Validate a recipe and approve its exact bytes on this machine

The approval covers every worktree of the same repository and ends the moment
one byte of the recipe changes.

Usage: phux project trust [--json] [TARGET]

Arguments:
  [TARGET]  Project name or directory (default: the current one).

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux project unlink`

```text
Clear a session's project link; it sorts by its repository again

Only the link is cleared, never the free-text project a recipe or archive
recorded.

Usage: phux project unlink [--json] [--remote <HOST>] <SESSION>

Arguments:
  <SESSION>  Session name or key (`^ab23cd`).

Flags:
      --json           Print JSON instead of text (`phux help json`).
      --remote <HOST>  Use the server on another machine (`phux help remote`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux project untrust`

```text
Withdraw this machine's approval of a recipe

Usage: phux project untrust [--json] [TARGET]

Arguments:
  [TARGET]  Project name or directory (default: the current one).

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux rec`

```text
Record a pane to a cast, GIF, or APNG

Exports an asciinema cast, an animated GIF, or an APNG. TARGET is a selector
(default: the focused pane). Recording one pane neither attaches the session nor
resizes the pane.

--composited records the whole session the way `phux --rec` does (tiled panes,
dividers, status bar, sidebar) into a virtual viewport of --size pixels (default
1920x1080, 240x67 cells); real panes keep their size.

The format follows the output extension (.cast, .gif, .png, .apng) unless
--format is given. --from re-renders an existing recording. `phux rec mark
LABEL` posts a marker to every recording in progress.

Usage: phux rec [FLAGS] [TARGET] [SUBCOMMAND]

Commands:
  mark  Post an asciicast marker to every recording in progress
  help  Print this message or the help of the given subcommand(s)

Arguments:
  [TARGET]  Pane selector, or the session to composite. Defaults to the focused
            pane, or the attached session with --composited.

Flags:
  -o, --out <PATH>             Output path. The extension picks the format
                               unless --format is given; a path with no
                               extension gets `.gif`. Required to capture or
                               re-render; `phux rec mark` does not take it.
      --format <FMT>           Output format, overriding the extension.
                               [possible values: cast, gif, apng]
      --from <FILE>            Re-render an existing .cast instead of capturing
                               a live pane.
      --duration <DURATION>    Stop after this long (default: until Ctrl-C or
                               the pane exits). A bare number is seconds.
      --fps <FPS>              Animation sample rate for GIF/APNG output.
                               (default: 10)
      --idle-limit <DURATION>  Collapse any pause longer than this down to it. A
                               bare number is seconds. 0 disables.
                               (default: 2s)
      --max-bytes <BYTES>      Stop encoding and warn once the output reaches
                               BYTES.
                               (default: 8388608)
      --cast-version <N>       asciicast format version to write (2 is the
                               interoperable default).
                               (default: 2)
      --composited             Record the session composite at a virtual
                               viewport. Attaches with a zero size vote and
                               never resizes real panes.
      --size <WIDTHxHEIGHT>    Pixel size of the virtual viewport,
                               `WIDTHxHEIGHT`. `1920x1080` is the default. The
                               cast grid is that size floored to an 8x16 cell.
      --speed-marked <FACTOR>  Play each marked span this many times faster when
                               rendering a GIF or APNG. Greater than 1 and at
                               most 100. The .cast is unchanged.
      --marker-labels          Draw the opening marker's label on rendered
                               GIF/APNG frames.
      --json                   Print JSON instead of text (`phux help json`).
  -h, --help                   Print help

Global flags:
      --socket <PATH>          Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>           Colour: auto (default), always, never

Examples:
    $ phux rec -o demo.gif

    $ phux rec -o demo.cast --duration 30 work:1.0

    $ phux rec --composited --size 1920x1080 -o demo.cast work

    $ phux rec --from demo.cast -o demo.gif --speed-marked 2 --marker-labels
```

## `phux rec mark`

```text
Post an asciicast marker to every recording in progress

Usage: phux rec mark [--json] <LABEL>

Arguments:
  <LABEL>  Label stored on the marker. At most 256 characters; empty is allowed.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux relaunch`

```text
Start a stopped pane again

Starts a new run of `TARGET` through a current trusted host template. An
archived raw command requires `--approve-raw`: print its exact recipe and
explicitly confirm it on the local owner socket. Never replaces a running or
uncertain execution.

Usage: phux relaunch [--approve-raw] [--json] <TARGET>

Arguments:
  <TARGET>  The pane to start again.

Flags:
      --approve-raw    Review the complete raw archived recipe and explicitly
                       approve this one operation interactively. Local owner
                       only; never implied by --json.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux relaunch @7

    $ phux relaunch --approve-raw ^3f9a2c

See also: `phux restore` relaunches every pane a server restart ended, and `phux
mission restore` brings back an archived task.
```

## `phux relay`

```text
Run a relay, enroll routes, or connect a server to one

The relay is a separate rendezvous process for reaching a phux server that
cannot accept inbound connections: the server dials out and registers a tunnel
for a named route, consumers dial in naming that route, and the relay splices
the two as opaque bytes. `run` serves, `pair` enrolls a route and mints its
token, and `connect` hands that token to the server's `[[connector]]`.

Usage: phux relay <SUBCOMMAND>

Commands:
  connect  Have this machine's server dial a relay with a route's token
  pair     Enroll a route and mint (or rotate) its tunnel token
  run      Run the relay in the foreground
  help     Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux relay run --listen 0.0.0.0:7443

    $ phux relay pair --route studio

    $ phux relay connect relay.example.com:7443
```

## `phux relay connect`

```text
Have this machine's server dial a relay with a route's token

Reads the tunnel token `phux relay pair` printed from stdin (paste it at the
prompt, or pipe it), stores it owner-only under the state directory, and writes
the `[[connector]]` entry for RELAY, replacing one for the same relay. A
connector needs `[policy] mode = "paired"`, so an unset mode is set. A running
server is restarted in place, panes kept, and the command waits for the tunnel;
otherwise the server dials when it next starts. Then `phux pair --relay-route
ROUTE` mints device links.

Usage: phux relay connect [--cert-fingerprint <FP>] [--json] <HOST:PORT>

Arguments:
  <HOST:PORT>  The relay's `HOST:PORT`, as consumers and this server reach it.

Flags:
      --cert-fingerprint <FP>  The relay certificate's SHA-256 fingerprint `phux
                               relay pair` printed. Required unless RELAY is
                               loopback.
      --json                   Print JSON instead of text (`phux help json`).
  -h, --help                   Print help

Global flags:
      --socket <PATH>          Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>           Colour: auto (default), always, never
```

## `phux relay pair`

```text
Enroll a route and mint (or rotate) its tunnel token

Writes one entry binding a fresh secret token to NAME in the relay's route-token
store and prints the token once, with the relay certificate's SHA-256
fingerprint and the `phux relay connect` command that hands both to the phux
server. Pairing a route that is already enrolled REPLACES its token (rotation) —
exactly one token per route. Revoke a route by deleting its line from the store.
This never contacts a running relay; a running relay picks the change up at the
next tunnel handshake.

Usage: phux relay pair --route <NAME> [--json]

Flags:
      --route <NAME>   Route name the token is bound to. Consumers select the
                       route via the TLS server name, so it must be a lowercase
                       DNS label: `[a-z0-9-]`, at most 63 characters, no leading
                       or trailing hyphen. Anything else is rejected, never
                       normalized.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux relay run`

```text
Run the relay in the foreground

Binds one QUIC endpoint on LISTEN and serves both relay legs on it: phux servers
dial out from behind NAT and register a tunnel for their enrolled route, and
remote consumers dial in naming a route, each spliced onto that route's live
tunnel as opaque bytes. Enroll routes with `phux relay pair`; the token store is
re-read whenever it changes, so pairing a new route (or revoking one by deleting
its line) needs no restart. Logs each tunnel and bridged consumer on stderr.
Serves until Ctrl-C.

Usage: phux relay run --listen <HOST:PORT> [--max-conns <N>]

Flags:
      --listen <HOST:PORT>  Address the relay's QUIC endpoint binds (e.g.
                            `0.0.0.0:4433`). Always explicit — there is no
                            default listen address, so exposing the relay
                            requires typing where.
      --max-conns <N>       Maximum concurrent connections, tunnels and
                            consumers combined. An over-cap connection is
                            refused after its handshake completes; existing
                            connections are unaffected.
                            (default: 64)
  -h, --help                Print help

Global flags:
      --socket <PATH>       Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>        Colour: auto (default), always, never
```

## `phux rename`

```text
Rename a session or a pane

`TARGET` is a session name, or a pane selector (`@N`, `name:N.M`, a key
`^ab23cd`) whose label to set. An unknown `TARGET`, or a session `NEW_NAME`
already in use, is an error.

Usage: phux rename [--json] [--remote <HOST>] <TARGET> <NEW_NAME>

Arguments:
  <TARGET>    Current session name, or a pane selector.
  <NEW_NAME>  New name.

Flags:
      --json           Print JSON instead of text (`phux help json`).
      --remote <HOST>  Use the server on another machine (`phux help remote`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux rename work build

    $ phux rename @7 server
```

## `phux reopen`

```text
Bring back the pane, tab or session closed last

A close from an app that offers Undo Close keeps the program running, with its
scrollback, for that app's time limit. Until then this puts it back where it
stood and prints a pane it brought back. Exits 1 when nothing is left to reopen.

Usage: phux reopen [--json]

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux reopen
```

## `phux report`

```text
Capture or list local bug reports

Bare `phux report` lists bundles, newest first. `phux report show [ID]` prints
one `report.md`. `phux report new` writes a logs-and-version bundle; the TUI
action `report-bug` (`C-a B`) also includes the live session, pane, and screen.

Usage: phux report [--json] [SUBCOMMAND]

Commands:
  new   Write a logs-and-version bundle (no live screen)
  show  Print one report
  help  Print this message or the help of the given subcommand(s)

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux report

    $ phux report new "attach hangs after sleep"

    $ phux report show
```

## `phux report new`

```text
Write a logs-and-version bundle (no live screen)

Prefer the TUI action (`C-a B`) while attached so the session and pane are
included.

Usage: phux report new [--stdin] [--json] [NOTE]…

Arguments:
  [NOTE]…  Optional free-text description of what went wrong.

Flags:
      --stdin          Take the session, pane and screen as JSON from standard
                       input.

                       A terminal UI that runs beside phux tells it this way.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux report show`

```text
Print one report

Omit ID to show the latest.

Usage: phux report show [--json] [ID]

Arguments:
  [ID]  Report id (`r-…`), or `latest`.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux resize`

```text
Set a pane's grid size

Names one pane and gives it an exact cell geometry, without attaching or a TTY.
Under the default `window-size = "smallest"` policy the next attach, detach, or
resize of a client's terminal recomputes the size; set `window-size = "manual"`
when an explicit size must hold. The verb reads the server's real size back and
exits nonzero if it is not the one you asked for.

Usage: phux resize [--json] <TARGET> <COLSxROWS>

Arguments:
  <TARGET>     Target selector: session, session:tab, session:tab.pane, @id, or
               `.` (focused). `=` is unsupported by headless commands.
  <COLSxROWS>  New grid size, e.g. 120x40. Both axes are whole numbers of cells
               and at least 1.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux resize demo 120x40

    $ phux resize --json @7 200x50
```

## `phux resource`

```text
Inspect a resource or wait for its process to exit

`show` reads one resource's record. `wait` blocks until its process ends (exit
0), reports one already gone (exit 1), or gives up at `--timeout` (exit 124),
and prints a cursor that resumes it. `methods` lists what the resource answers.
None of them attaches or resizes.

Usage: phux resource <SUBCOMMAND>

Commands:
  execution  Read or wait for one exact durable execution; outputs JSON
  list       List durable resources in a session, including headless processes
  methods    List the methods a resource answers on this server
  show       Show one resource: kind, lifecycle, exit, process, tags, agent
  wait       Wait until a resource's process exits
  help       Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux resource show @7

    $ phux resource wait --timeout 60 @7

    $ phux resource methods @7
```

## `phux resource execution`

```text
Read or wait for one exact durable execution; outputs JSON

Usage: phux resource execution --request-json <JSON> [--remote <HOST>]

Flags:
      --request-json <JSON>  Exact execution identity and optional
                             `timeout_secs` as a JSON object.
      --remote <HOST>        Read from a registered remote host instead of the
                             local socket.
  -h, --help                 Print help

Global flags:
      --socket <PATH>        Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>         Colour: auto (default), always, never
```

## `phux resource list`

```text
List durable resources in a session, including headless processes

Usage: phux resource list --session <KEY>

Flags:
      --session <KEY>  Full destination session key.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux resource methods`

```text
List the methods a resource answers on this server

Each method's verb, whether it changes state, and whether it is available here,
with the reason when it is not. Listing a method grants nothing.

Usage: phux resource methods [--json] <TARGET>

Arguments:
  <TARGET>  Target selector. A direct id (`@N`, `host/@N`) is read as given.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux resource show`

```text
Show one resource: kind, lifecycle, exit, process, tags, agent

Prints `key: value` lines, or with `--json` the stable document. `controller` is
the connection that last typed into a pane, or `null`. `ports` lists the TCP
ports the pane's processes listen on; its `pid` may be seconds stale: never
signal it.

Usage: phux resource show [--json] [TARGET]

Arguments:
  [TARGET]  Target selector. A direct id (`@N`, `host/@N`) is read as given.
            Omit it inside a pane to show that pane (`$PHUX_TERMINAL_ID`);
            elsewhere the default is the most-recently-focused pane.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux resource wait`

```text
Wait until a resource's process exits

Exit 0 when it exited, 1 when it is gone (closed unretained, or never existed),
124 at `--timeout`, 2 for a bad argument. `--json` carries the exit status or
signal and a `cursor` for `--after`.

Usage: phux resource wait [FLAGS] <TARGET>

Arguments:
  <TARGET>  Target selector. A direct id (`@N`) is used as given, so a resource
            that already exited can still be waited on.

Flags:
      --timeout <DURATION>  Give up after this long (exit 124), counted from the
                            start of the command. A bare number is seconds.
                            Default: wait forever.
      --after <CURSOR>      Resume from the cursor a previous `resource wait` or
                            `watch` printed: a close the server still holds is
                            replayed instead of read as gone. A cursor from
                            another server run is ignored.
      --json                Print JSON instead of text (`phux help json`).
  -h, --help                Print help

Global flags:
      --socket <PATH>       Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>        Colour: auto (default), always, never
```

## `phux restore`

```text
Relaunch every pane a server restart ended

Starts each pane whose process ended because the server stopped, and each pane
imported but never started, in its session and directory, through a current
trusted host template. A saved raw command no template admits is refused; its
line names `phux relaunch ^KEY --approve-raw`. Prints one summary line plus one
line per refused pane.

Usage: phux restore [FLAGS] [SESSION]

Arguments:
  [SESSION]  Only this session's panes.

Flags:
  -v, --verbose        Print one line per pane, not a summary.
      --dry-run        Print what each pane would run, including an escaped OSC
                       7577 command, and change nothing.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux restore

    $ phux restore --dry-run work

See also: `phux relaunch` starts one stopped pane, and `phux mission restore`
brings back an archived task.
```

## `phux rm`

```text
Remove a stopped pane, or delete an empty session

`TARGET` is a pane selector (`@N`, `name:N.M`, a key `^ab23cd`) whose process
has ended, or a session name with no panes. A pane that still runs, or a session
that still has panes, is refused: stop it with `phux kill` first.

Usage: phux rm [--yes] [--json] <TARGET>

Arguments:
  <TARGET>  The pane or session to remove.

Flags:
      --yes            Remove without asking. Without it, `phux rm` asks on a
                       terminal and refuses with exit 2 when stdin is not one.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux rm @7

    $ phux rm --yes work

See also: `phux kill` stops a pane or session that still runs.
```

## `phux run`

```text
Run a command in a pane and capture its exit code

Reports the command's exit code, output, and duration. It drives sh, bash, zsh,
and fish, and refuses (exit 2) when a shell is not what is reading the pane
unless `--force` is given. The process exit code mirrors the command's, and is
125 when `phux` gives up on `--timeout`. Giving up does not stop the command or
retract input already delivered. The pane is neither attached nor resized.

Flags (`--timeout`, `--force`, `--json`, `--socket`) MUST precede TARGET, or
they are swallowed into the trailing command.

Usage: phux run [FLAGS] <TARGET> <COMMAND>…

Arguments:
  <TARGET>    Target selector: session, session:tab, session:tab.pane, @id, or
              `.` (focused). `=` is unsupported by headless commands.
  <COMMAND>…  The command line: all trailing args, joined with spaces.

Flags:
      --timeout <DURATION>  Give up after this long (exit 125), counted from the
                            start of the command. A bare number is seconds.
                            Default: 10m. Pass 0 to wait indefinitely.
      --force               Skip the available-shell precondition. Types the
                            command line into the pane whatever is running
                            there.
      --json                Print JSON instead of text (`phux help json`).
  -h, --help                Print help

Global flags:
      --socket <PATH>       Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>        Colour: auto (default), always, never

Examples:
    $ phux run build "cargo test"

    $ phux run --timeout 30 work:1.0 "cargo test"
```

## `phux runtime-info`

```text
Inspect this binary's protocol and capabilities

Usage: phux runtime-info [--json]

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux runtime-info

    $ phux runtime-info --json
```

## `phux search`

```text
Find text across every pane

Searches the screen and recent history of every pane this caller may read,
newest first: each line names the pane, its session, how many lines up the match
is, and the line. A pane the caller's key may not observe is skipped. Each pane
contributes at most 20 lines from its last 10000 rows. The match is a
case-sensitive substring, as copy-mode search is. Exits 0 with a hit and 1 with
none.

Usage: phux search [--limit <N>] [--json] <PATTERN>

Arguments:
  <PATTERN>  The text to find.

Flags:
      --limit <N>      Print at most this many lines.
                       (default: 50)
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux search "connection refused"

    $ phux search --json --limit 5 panicked
```

## `phux seen`

```text
Mark a pane seen on every client

Clears the pane's unseen mark. The server marks a pane when it prints, rings its
bell, or its agent finishes while no client shows it; `phux ls --json` lists the
mark as `unseen`. A session, tab or tag target clears every pane it holds now.

Usage: phux seen [--json] <TARGET>

Arguments:
  <TARGET>  The pane, or the session, tab or tag whose panes to clear.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux seen @4

    $ phux seen work
```

## `phux send-keys`

```text
Send keys to a pane

Each KEY is a named key or a literal string. A key is any `[keybindings]` name
(`Enter`, `Tab`, `BackTab`, `Escape`, `Space`, `Backspace`, `Up`, `Down`,
`Left`, `Right`, `Home`, `End`, `PageUp`, `PageDown`, `Insert`, `Delete`,
`F1`-`F24`) or tmux name (`PPage`, `NPage`, `IC`, `DC`, `BTab`, `BSpace`), in
any case, optionally after `C-`, `M-` or `S-` (`C-c`, `M-x`, `C-Space`). A word
written like a key name that is none (`PageUpp`, `F25`, `C-cc`) is refused with
exit 2 and nothing is sent; any other word is text. A literal run immediately
before `Enter` is delivered as a paste followed by the real key, and all the
keys reach the pane as one unit that no other client's input can split. The pane
is neither attached nor resized.

Flags (`--json`, `--socket`) MUST precede TARGET: anything after TARGET is taken
as a key to send, and a word spelled like a flag there (`--json`) is refused
with exit 2. Type such text with `phux paste`.

A failure partway carries `error.recovery` in `--json`: part of the keys reached
the pane, so read it before sending again.

With `--when-quiet`, the server holds the keys until no attached client has
typed into the pane for that long and no typed line is left unsubmitted, then
writes them whole. If that does not happen within `--timeout`, nothing is sent
and it exits 124.

Usage: phux send-keys [FLAGS] <TARGET> <KEYS>…

Arguments:
  <TARGET>  Target selector: session, session:tab, session:tab.pane, @id, or `.`
            (focused). `=` is unsupported by headless commands.
  <KEYS>…   Keys to send: named keys and/or literal strings, in order.

Flags:
      --when-quiet <DURATION>  Hold the keys until nobody has typed into the
                               pane for this long and no typed line is pending,
                               then send them whole. A bare number is seconds.
                               Use it when a person may be typing in the pane.
      --timeout <DURATION>     With `--when-quiet`, give up after this long,
                               send nothing, and exit 124. A bare number is
                               seconds. Defaults to 60s.
      --json                   Print JSON instead of text (`phux help json`).
  -h, --help                   Print help

Global flags:
      --socket <PATH>          Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>           Colour: auto (default), always, never

Examples:
    $ phux send-keys demo "echo hi" Enter

    $ phux send-keys work:1.0 C-c

    $ phux send-keys --when-quiet 2 --timeout 5m @7 "run the tests" Enter
```

## `phux server`

```text
Run a server in the foreground

Binds a Unix domain socket, pre-seeds a session whose first pane runs the user's
`$SHELL`, and serves clients until Ctrl-C.

This is a phux 2.0 server, unless `--socket` or `PHUX_SOCKET` names a
`phux.sock`: that is a 1.x one. Few commands of 1.x do not work on 2.0 yet, and
say so.

Usage: phux server [FLAGS] [SUBCOMMAND]

Commands:
  permissions  Show the macOS privacy grants the running server holds
  restart      Stop the server and start it again, then relaunch its panes
  restore      Put a backup in the place of a damaged store (phux 2.0)
  stop         Stop the server, which ends every program in it
  help         Print this message or the help of the given subcommand(s)

Flags:
      --ensure                    Ensure the selected local socket accepts, then
                                  exit without a TUI. Reuses a live server or
                                  starts one, within 10 seconds. Exits 0 only
                                  after a successful socket connection.
      --json                      Print JSON instead of text (`phux help json`).
      --log-level <LEVEL>         Set the minimum server log level, overriding
                                  `RUST_LOG`.
                                  [possible values: off, error, warn, info,
                                  debug, trace]
      --session <SESSION>         Name of the pre-seeded session. Matches what
                                  `phux attach <name>` will request. A 2.0
                                  server seeds none when it has sessions from
                                  before.
                                  (default: default)
      --listen <HOST:PORT>        Also accept WebSocket clients on this
                                  `HOST:PORT` (the UDS stays on). Needs
                                  `[policy] mode = "paired"`; a routable address
                                  also requires a `phux pair` token. Overrides
                                  `$PHUX_WS_ADDR`.
      --quic <HOST:PORT>          Also accept QUIC clients on this `HOST:PORT`
                                  (the UDS stays on). Needs `[policy] mode =
                                  "paired"`; a routable address also requires a
                                  `phux pair` token. Overrides
                                  `$PHUX_QUIC_ADDR`.
      --connect <HOST:PORT>       Dial one relay outbound on `HOST:PORT`, using
                                  a matching `[[connector]]` entry's token file
                                  and certificate pin. Needs `[policy] mode =
                                  "paired"`. Without this flag, every configured
                                  connector is supervised.
      --hub                       Run as a hub: dial and keep one outbound link
                                  to each enabled `[[satellites]]` machine in
                                  `config.toml`. A malformed endpoint or a
                                  duplicate machine name fails startup.
      --exit-after-idle <DURATION>  Exit once no client has been connected for
                                  this long (1s to 24h; a bare number is
                                  seconds), even if panes are still running,
                                  counted from startup. For ephemeral test or
                                  CI servers. Without it the server lives
                                  until its last pane is gone.
      --autosave <PATH>           Deprecated: the server keeps its sessions
                                  across a restart itself. Still keeps the
                                  archive `phux archive export` writes at PATH
                                  up to date, and on a fresh start imports the
                                  sessions PATH has and the server lacks.
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>              Colour: auto (default), always, never

Examples:
    $ phux server

    $ phux server --log-level debug

    $ phux server --ensure

    $ phux server --quic 0.0.0.0:8788

See also: `phux service` keeps a server running across logout and reboot.
```

## `phux server permissions`

```text
Show the macOS privacy grants the running server holds

macOS charges every program in a pane to the server, so Full Disk Access, Screen
Recording and Accessibility are the server's to hold. Lists each as `granted`,
`denied`, `not_determined` or `unknown`, plus the program macOS charges them to.
Probing never prompts and does not start a server.

Usage: phux server permissions [--json] [--open <SERVICE>]

Flags:
      --json            Print JSON instead of text (`phux help json`).
      --open <SERVICE>  Open SERVICE's pane in System Settings and print the
                        path to add there: the `phux Server` bundle through its
                        `Current` link, or the app macOS charges the server to.
                        Works without a server.
                        [possible values: full-disk-access, screen-recording,
                        accessibility]
  -h, --help            Print help

Global flags:
      --socket <PATH>   Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>    Colour: auto (default), always, never
```

## `phux server restart`

```text
Stop the server and start it again, then relaunch its panes

Restarts through the `phux service` unit when one supervises the server, so it
keeps the unit's arguments (`--hub`, listeners); otherwise starts it the way any
`phux` command would. The new server relaunches every pane the stop ended
(`restore.on-start`; with it off, this runs `phux restore`). The panes' programs
start again, which is what applies a macOS permission granted while the server
ran.

Usage: phux server restart [--json]

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux server restore`

```text
Put a backup in the place of a damaged store (phux 2.0)

A 2.0 server copies its sessions each day and keeps the last three copies. When
its store is damaged it does not start, and this puts the newest copy back; what
was done since is lost. The server must not run. The files it replaces stay
beside the new ones, under a name with `replaced` in it.

Usage: phux server restore [FLAGS]

Flags:
      --from <FILE>    Take this backup, not the newest, whichever server it is
                       of.
      --empty          Begin with no sessions, not with a backup. Computers that
                       are linked to this one see it as a new computer.
      --from-1x        Take the sessions of phux 1.x again, as the first start
                       of a 2.0 server does.
  -y, --yes            Replace the store without asking.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux server stop`

```text
Stop the server, which ends every program in it

Names the sessions and counts the programs that end, then asks; `--yes` stops at
once. The sessions themselves stay in the server's store: the next start
relaunches them (`restore.on-start`). A `phux service` unit does not start the
server again by itself.

Usage: phux server stop [-y --yes] [--json]

Flags:
  -y, --yes            Stop without asking.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux service`

```text
Keep a server running across logout and reboot

Generates this host's per-user service unit (a `launchd` `LaunchAgent` on macOS,
a systemd user unit on Linux) so a rebooted host comes back with a server. A
restarted server keeps its sessions; `phux restore` relaunches their processes.

Usage: phux service <SUBCOMMAND>

Commands:
  install     Write the unit and hand it to the init system
  logs        Show the supervised server's log
  prune-logs  Delete the accumulated per-pid `client-*.log` files
  reconcile   Bring an installed unit's restart policy up to date, in place
  status      Report whether a unit is installed and running
  uninstall   Unload the unit and remove what `install` wrote
  help        Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux service install

    $ phux service status

    $ phux service logs -f

See also: `phux server` runs a server in the foreground.
```

## `phux service install`

```text
Write the unit and hand it to the init system

Idempotent: rerunning reconciles an existing unit, so changing a listener
address is `install` again with the new flag.

Usage: phux service install [FLAGS]

Flags:
      --quic <HOST:PORT>    Accept QUIC clients on this `HOST:PORT`. A routable
                            address requires a `phux pair` token. Needs
                            `[policy] mode = "paired"`: with no mode set,
                            install writes it; `local` is refused.
      --listen <HOST:PORT>  Accept WebSocket clients on this `HOST:PORT`. The
                            fallback for networks that block UDP.
      --restore             Keep a session archive beside the server
                            (`--autosave`). The server keeps its sessions across
                            a restart either way.
      --hub                 Run the supervised server as a hub. The service
                            loads enabled `[[satellites]]` entries and keeps
                            their links connected across login, logout, and
                            reboot.
      --adopt               Never stop a running server to install. When one is
                            live, write the unit and arm it instead of loading
                            it, so the supervisor takes over the next time a
                            server starts. Without this, an install over a live
                            server is refused.
      --print               Print the unit (and the restore wrapper) to stdout
                            without writing or loading anything.
      --json                Print JSON instead of text (`phux help json`).
  -h, --help                Print help

Global flags:
      --socket <PATH>       Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>        Colour: auto (default), always, never
```

## `phux service logs`

```text
Show the supervised server's log

Usage: phux service logs [-f --follow] [-n --lines <LINES>]

Flags:
  -f, --follow         Follow the log as it grows.
  -n, --lines <LINES>  How many trailing lines to show.
                       (default: 200)
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux service prune-logs`

```text
Delete the accumulated per-pid `client-*.log` files

Usage: phux service prune-logs [--dry-run] [--json]

Flags:
      --dry-run        Report how many would be removed, and remove nothing.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux service reconcile`

```text
Bring an installed unit's restart policy up to date, in place

Rewrites only the keys that carry the restart policy and leaves the rest of the
unit alone. Nothing is stopped. On macOS the corrected policy takes effect at
the next login or reboot.

Usage: phux service reconcile [--print] [--json]

Flags:
      --print          Print the reconciled unit to stdout without writing
                       anything.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux service status`

```text
Report whether a unit is installed and running

Usage: phux service status [--json]

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux service uninstall`

```text
Unload the unit and remove what `install` wrote

Usage: phux service uninstall [--json]

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux share`

```text
Read and write a share, or mint and revoke a grant

`create`, `ls`, `read`, `write`, `edit`, `mv`, `rm`, `restore`, `grep`, and
`changes` use the server. Shares are on unless `[share] enabled` is false.
`grant`, `grants`, and `revoke` write the workload registry on this machine and
never a terminal scope.

Usage: phux share [--json] <SUBCOMMAND>

Commands:
  changes  Follow changes after a sequence number
  confirm  Release one held share removal
  create   Make a share directory and print the config lines for it
  edit     Replace the one occurrence of `--old` with `--new`
  grant    Mint a folder-scoped share grant
  grants   List share grants
  grep     Search files in a share
  link     Print a read-only browser link to one session
  ls       List one directory in a share
  mv       Move one file, replacing the destination only when `--to-rev` matches
  pull     Copy files from a share onto this machine
  push     Copy files from this machine onto a share
  read     Print one file
  restore  Put back the newest unexpired trash copy of one file
  revoke   Revoke a share grant
  rm       Remove one file
  write    Replace one file from a path or from stdin
  help     Print this message or the help of the given subcommand(s)

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux share create --path /srv/docs docs

    $ phux share ls docs

    $ phux share read docs notes.md

See also: `phux cp` copies one file between machines, and `phux upload` and
`phux download` move one file to or from a server.
```

## `phux share changes`

```text
Follow changes after a sequence number

Usage: phux share changes [FLAGS] <NAME>

Arguments:
  <NAME>  Share name.

Flags:
      --after <AFTER>    Return rows with a sequence greater than this.
                         (default: 0)
      --wait <DURATION>  How long to wait for a row, at most 1m. A bare number
                         is seconds. Zero returns what is already there.
                         (default: 0)
      --limit <LIMIT>    Most rows to return. At most 1000.
                         (default: 100)
  -h, --help             Print help

Global flags:
      --socket <PATH>    Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>     Colour: auto (default), always, never
      --json             Print JSON instead of text (`phux help json`).
```

## `phux share confirm`

```text
Release one held share removal

Usage: phux share confirm <ID>

Arguments:
  <ID>  Approval id from the hold.

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
      --json           Print JSON instead of text (`phux help json`).
```

## `phux share create`

```text
Make a share directory and print the config lines for it

Usage: phux share create --path <PATH> <NAME>

Arguments:
  <NAME>  Share name.

Flags:
      --path <PATH>    Directory. `~` is your home. Not `/`, your home itself,
                       or a path inside `.git`.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
      --json           Print JSON instead of text (`phux help json`).
```

## `phux share edit`

```text
Replace the one occurrence of `--old` with `--new`

Usage: phux share edit <FLAGS> <NAME> <PATH>

Arguments:
  <NAME>  Share name.
  <PATH>  Path inside the share.

Flags:
      --old <OLD>            Text that must occur once in the file.
      --new <NEW>            Text that replaces that occurrence.
      --base-rev <BASE_REV>  Edit only when the file's revision is this.
  -h, --help                 Print help

Global flags:
      --socket <PATH>        Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>         Colour: auto (default), always, never
      --json                 Print JSON instead of text (`phux help json`).
```

## `phux share grant`

```text
Mint a folder-scoped share grant

NAME is the share folder (1 to 64 of a-z, 0-9, and '-'). An optional /prefix is
a relative path inside it. The grant is a share credential, not a terminal scope
and not a linked machine. It expires: the default is 1h and the longest is 12h.
`--no-expiry` is refused. Without `--ticket`, a certificate or CSR is read the
same way as `phux workload add-key`. `--ticket` prints a single-use enrollment
secret instead of reading a key.

Usage: phux share grant <FLAGS> <NAME[/PREFIX]>

Arguments:
  <NAME[/PREFIX]>  `NAME` or `NAME/prefix`.

Flags:
      --access <ACCESS>  `ro` or `rw`.
                         [possible values: ro, rw]
      --ttl <DURATION>   Lifetime, at most 12h. A bare number is seconds.
                         (default: 1h)
      --no-expiry        Refused. A share grant always expires.
      --ticket           Print a single-use enrollment ticket instead of reading
                         a key.
      --file <PATH>      Read the certificate or CSR from this file instead of
                         stdin.
      --cert-out <PATH>  New file to write the certificate issued for a CSR to.
      --cert-stdout      Print the certificate chain issued for a CSR on stdout.
  -h, --help             Print help

Global flags:
      --socket <PATH>    Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>     Colour: auto (default), always, never
      --json             Print JSON instead of text (`phux help json`).
```

## `phux share grants`

```text
List share grants

Usage: phux share grants

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
      --json           Print JSON instead of text (`phux help json`).
```

## `phux share grep`

```text
Search files in a share

Usage: phux share grep [FLAGS] <NAME> <PATTERN>

Arguments:
  <NAME>     Share name.
  <PATTERN>  Pattern. A regex unless `--fixed`.

Flags:
      --prefix <PREFIX>           Directory or file inside the share. Omit to
                                  search the top.
      --fixed                     Match the pattern as text, not as a regex.
      --context <CONTEXT>         Lines to keep before and after a match.
                                  (default: 0)
      --max-matches <MAX_MATCHES>  Most matching lines to return. The server
                                  also stops at 10000 and at 1 MiB of match
                                  text.
      --all                       Search files larger than 8 MiB.
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>              Colour: auto (default), always, never
      --json                      Print JSON instead of text (`phux help json`).
```

## `phux share link`

```text
Print a read-only browser link to one session

Anyone with the link watches SESSION live in a browser and cannot type, resize,
or reach another session. It ends at `--ttl` or on `phux pair revoke ID`; `phux
pair ls` lists it. Needs a WebSocket listener (`[policy] mode = "paired"`). The
link is a secret.

Usage: phux share link [--ttl <DURATION>] [--host <HOST:PORT>] <SESSION>

Arguments:
  <SESSION>  Session name.

Flags:
      --ttl <DURATION>    Lifetime, at most 1d. A bare number is seconds.
                          (default: 1h)
      --host <HOST:PORT>  The `HOST:PORT` or `wss://` URL browsers dial, instead
                          of the listener's own address.
  -h, --help              Print help

Global flags:
      --socket <PATH>     Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>      Colour: auto (default), always, never
      --json              Print JSON instead of text (`phux help json`).
```

## `phux share ls`

```text
List one directory in a share

Usage: phux share ls [--prefix <PREFIX>] <NAME>

Arguments:
  <NAME>  Share name.

Flags:
      --prefix <PREFIX>  Directory inside the share. Omit to list the top.
  -h, --help             Print help

Global flags:
      --socket <PATH>    Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>     Colour: auto (default), always, never
      --json             Print JSON instead of text (`phux help json`).
```

## `phux share mv`

```text
Move one file, replacing the destination only when `--to-rev` matches

Usage: phux share mv [--from-rev <FROM_REV>] [--to-rev <TO_REV>] <ARGS>…

Arguments:
  <NAME>  Share name.
  <FROM>  Path to move.
  <TO>    Path to move it to.

Flags:
      --from-rev <FROM_REV>  Move only when the source revision is this.
      --to-rev <TO_REV>      Move only when the destination revision is this. A
                             missing destination is revision 0. Omitted, the
                             destination must be absent.
  -h, --help                 Print help

Global flags:
      --socket <PATH>        Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>         Colour: auto (default), always, never
      --json                 Print JSON instead of text (`phux help json`).
```

## `phux share pull`

```text
Copy files from a share onto this machine

Every name is checked with
[`SharePath::parse`](phux_protocol::share::SharePath::parse) before it is placed
under DEST. The folder store is not in this build, so an authorized copy returns
`not_yet_available` (S04).

Usage: phux share pull <NAME[/PREFIX]> <DEST>

Arguments:
  <NAME[/PREFIX]>  `NAME` or `NAME/prefix`.
  <DEST>           Directory to write into.

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
      --json           Print JSON instead of text (`phux help json`).
```

## `phux share push`

```text
Copy files from this machine onto a share

A stale revision writes a conflict copy beside the file. The folder store is not
in this build, so the transfer returns `not_yet_available` (S04) and does not
pretend the push landed.

Usage: phux share push <SOURCE> <NAME[/PREFIX]>

Arguments:
  <SOURCE>         Local file or directory.
  <NAME[/PREFIX]>  `NAME` or `NAME/prefix`.

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
      --json           Print JSON instead of text (`phux help json`).
```

## `phux share read`

```text
Print one file

Usage: phux share read <NAME> <PATH>

Arguments:
  <NAME>  Share name.
  <PATH>  Path inside the share.

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
      --json           Print JSON instead of text (`phux help json`).
```

## `phux share restore`

```text
Put back the newest unexpired trash copy of one file

Usage: phux share restore <NAME> <PATH>

Arguments:
  <NAME>  Share name.
  <PATH>  Path inside the share.

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
      --json           Print JSON instead of text (`phux help json`).
```

## `phux share revoke`

```text
Revoke a share grant

Refuses a terminal or linked-machine credential; those stay on `phux workload
revoke`. A `t-...` id withdraws an unspent share ticket.

Usage: phux share revoke <CREDENTIAL_ID>

Arguments:
  <CREDENTIAL_ID>  `sha256:...` from `phux share grants`, or an unspent share
                   ticket.

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
      --json           Print JSON instead of text (`phux help json`).
```

## `phux share rm`

```text
Remove one file

Usage: phux share rm [--base-rev <BASE_REV>] <NAME> <PATH>

Arguments:
  <NAME>  Share name.
  <PATH>  Path inside the share.

Flags:
      --base-rev <BASE_REV>  Remove only when the file's revision is this.
  -h, --help                 Print help

Global flags:
      --socket <PATH>        Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>         Colour: auto (default), always, never
      --json                 Print JSON instead of text (`phux help json`).
```

## `phux share write`

```text
Replace one file from a path or from stdin

Usage: phux share write [FLAGS] <NAME> <PATH>

Arguments:
  <NAME>  Share name.
  <PATH>  Path inside the share.

Flags:
      --from <FROM>               Read these bytes instead of stdin.
      --if-absent                 Refuse when the file already exists.
      --idempotency-key <IDEMPOTENCY_KEY>  Return the first answer again when
                                  this write is repeated.

                                  The key is sent on the publishing request. The
                                  same key with a different request is refused.
      --base-rev <BASE_REV>       Publish only when the file's revision is this.
                                  A missing file is revision 0.
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>              Colour: auto (default), always, never
      --json                      Print JSON instead of text (`phux help json`).
```

## `phux signal`

```text
Send a signal to a pane's process group

Delivers a POSIX signal to the program in the resolved pane and every subprocess
it spawned; `phux kill` destroys the pane instead. `freeze` (SIGSTOP) pauses the
process and `resume` (SIGCONT) lets it run again.

Usage: phux signal [FLAGS] <TARGET> <SIGNAL>

Arguments:
  <TARGET>  Target selector (resolves to one pane).
  <SIGNAL>  Which signal to deliver.
            [possible values: interrupt, freeze, resume, terminate, kill]

Flags:
      --idempotency-key <HEX32>  Make the signal safe to retry: a repeat with
                                 the same key (32 hex digits) answers the first
                                 signal's result and delivers nothing. Needs a
                                 server new enough to keep the key.
      --yes                      Deliver `interrupt`, `terminate`, or `kill`
                                 without asking. Without it those three ask on a
                                 terminal and refuse with exit 2 when stdin is
                                 not one.
      --json                     Print JSON instead of text (`phux help json`).
  -h, --help                     Print help

Global flags:
      --socket <PATH>            Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>             Colour: auto (default), always, never

Examples:
    $ phux signal build freeze

    $ phux signal --yes . interrupt
```

## `phux skill`

```text
Print the agent skill this binary ships with

Prints it on stdout. The text is compiled into the executable, so it describes
the verbs and flags this build has. It contacts no server and reads no config.

Scopes are `quick` (core loop and safety), `agent` (lifecycle and identity),
`terminal` (screen and input mechanics), and `full` (everything, the default).

`phux skill setup` installs a small `phux` skill in each installed agent's skill
directory that points the agent here, plus Claude Code and Codex session hooks;
`status` reports them and `remove` takes them out.

Usage: phux skill [SCOPE] [SUBCOMMAND]

Commands:
  remove  Remove the skill stubs and hooks `phux skill setup` installed
  setup   Teach every installed agent about phux
  status  Report each agent's skill stub and hook without changing anything
  help    Print this message or the help of the given subcommand(s)

Arguments:
  [SCOPE]  Amount and subject of guidance to print.
           [possible values: quick, agent, terminal, full]
           (default: full)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux skill

    $ phux skill agent

    $ phux skill quick | pbcopy

    $ phux skill setup --dry-run
```

## `phux skill remove`

```text
Remove the skill stubs and hooks `phux skill setup` installed

Only files carrying phux's stub marker and the hooks phux added are removed; any
other skill or hook is left alone.

Usage: phux skill remove [FLAGS]

Flags:
      --agent <AGENT>  Only this agent (repeatable). Default: all four.
                       [possible values: claude, codex, opencode, pi]
      --project        Remove from this repository instead of the home
                       directory.
      --dry-run        Report what would change and change nothing.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux skill setup`

```text
Teach every installed agent about phux

Writes a stub skill named `phux` into each detected agent's user skill directory
(`~/.claude/skills`, and the shared `~/.agents/skills`) that tells the agent to
run `phux skill`. For Claude Code it also merges one `SessionStart` hook into
`~/.claude/settings.json`, and for Codex into `~/.codex/hooks.json` (or
`$CODEX_HOME/hooks.json`; Codex asks for `/hooks` approval). A `phux` skill phux
did not install is left alone and reported as a conflict.

Usage: phux skill setup [FLAGS]

Flags:
      --agent <AGENT>  Only this agent (repeatable). Default: every detected
                       agent.
                       [possible values: claude, codex, opencode, pi]
      --project        Install into this repository (`.claude/skills`,
                       `.agents/skills`, `.claude/settings.json`,
                       `.codex/hooks.json`) instead of the home directory.
      --dry-run        Report what would change and change nothing.
      --force          Write the stub over a `phux` skill phux did not install,
                       or beside a `using-phux` one.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux skill status`

```text
Report each agent's skill stub and hook without changing anything

Usage: phux skill status [FLAGS]

Flags:
      --agent <AGENT>  Only this agent (repeatable). Default: all four.
                       [possible values: claude, codex, opencode, pi]
      --project        Report the repository's skills instead of the home
                       directory's.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux slot`

```text
Stack several panes in one slot, one shown at a time

A slot shows one of its panes and keeps the others running at its size, so
switching never reflows. Attached clients switch what they show with their own
keys; `next` and `prev` here move the slot's default, what a fresh attach and
older clients show.

Usage: phux slot <SUBCOMMAND>

Commands:
  add   Stack PANE last in the slot showing TO
  next  Make the slot's next pane its default
  out   Give PANE a slot of its own, split beside the one it left
  prev  Make the slot's previous pane its default
  help  Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux slot add --to work:0.0 @9

    $ phux slot next

    $ phux slot out --split horizontal @9
```

## `phux slot add`

```text
Stack PANE last in the slot showing TO

PANE leaves wherever it was: its own split collapses, or it leaves another slot.

Usage: phux slot add --to <PANE> [--json] <PANE>

Arguments:
  <PANE>  The pane to stack.

Flags:
      --to <PANE>      Any pane of the slot it joins.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux slot next`

```text
Make the slot's next pane its default

Usage: phux slot next [--json] [PANE]

Arguments:
  [PANE]  Any pane of the slot; `.` for the focused pane.
          (default: .)

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux slot out`

```text
Give PANE a slot of its own, split beside the one it left

Usage: phux slot out [FLAGS] <PANE>

Arguments:
  <PANE>  The pane to take out.

Flags:
      --split <SPLIT>  Split axis: `horizontal` stacks the panes, `vertical`
                       places them side by side.
                       [possible values: horizontal, h, vertical, v]
                       (default: vertical)
      --ratio <RATIO>  Fraction left to the slot; strictly between 0 and 1.
                       (default: 0.5)
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux slot prev`

```text
Make the slot's previous pane its default

Usage: phux slot prev [--json] [PANE]

Arguments:
  [PANE]  Any pane of the slot; `.` for the focused pane.
          (default: .)

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux snapshot`

```text
Read a pane's screen, or a document, as text or JSON

Reads what is on screen as JSON (`--json`) or a boxed text view; piped, the text
is the rows alone. The read neither attaches nor resizes the pane, so it is safe
to poll a pane another client is using. Omit TARGET for the
most-recently-focused session.

A TARGET naming a document resource (`@N` or `^key`) is read by its kind: an
accessibility tree prints its JSON, a text document its content, and a pixel
surface needs `--out FILE`. The screen flags apply to a pane only.

Usage: phux snapshot [FLAGS] [TARGET]

Arguments:
  [TARGET]  Target selector. Omit for the most-recently-focused session.

Flags:
      --json            Print JSON instead of text (`phux help json`).
      --scrollback[=N]  Include all retained history above the viewport. Use
                        `--scrollback=N` for the most recent N rows; a following
                        word is TARGET, never N.
      --cells           Populate the JSON `cells` array with per-cell styles and
                        the prompt and command marks a shell reports (sparse).
                        No effect on the boxed view.
      --tail [N]        Return the last N rendered rows. Bare `--tail` returns
                        80; `--tail 0` returns all, capped at 10000. `--json`
                        keeps the whole viewport, so its row indices still
                        address the grid; `truncated` reports any dropped rows.
      --unwrap          Join soft-wrapped rows into logical lines. Cannot be
                        combined with `--cells`.
      --to-cursor       Drop the blank rows below the cursor, so the read ends
                        at a shell's prompt. `--tail N` then counts its N rows
                        back from there.
      --since-agent     Read only what the pane printed after its current agent
                        registered: all of it, or what `--scrollback` or
                        `--tail` bounds. Refused when no agent is registered in
                        the pane.
      --rendered        Emit the client's composited multi-pane view (layout,
                        dividers, status bar) as dense structured cells. Unlike
                        the default read this attaches, without resizing;
                        `--cols` / `--rows` size the composite.
      --format <FMT>    `text` is the default. `html` (inline-styled markup) and
                        `vt` (re-playable escape sequences) render through the
                        server's formatter, verbatim to stdout; `--json` emits
                        the document with `rendered` populated.
                        [possible values: text, html, vt]
      --out <FILE>      Write a document resource's content to this file, as
                        `phux agent surface|doc snapshot --out` does; a pixel
                        surface needs it. A terminal refuses it: its screen
                        prints on stdout.
      --cols <COLS>     Composited viewport width for `--rendered` (no TTY to
                        measure).
                        (default: 80)
      --rows <ROWS>     Composited viewport height for `--rendered`.
                        (default: 24)
  -h, --help            Print help

Global flags:
      --socket <PATH>   Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>    Colour: auto (default), always, never

Examples:
    $ phux snapshot work

    $ phux snapshot --scrollback @7

    $ phux snapshot --scrollback=40 work

    $ phux snapshot @7 --tail 40

    $ phux snapshot --to-cursor --tail 5 @7

    $ phux snapshot --since-agent --tail 200 @7

    $ phux snapshot --json work:1.0
```

## `phux spawn`

```text
Create a pane without attaching

With `--target`, the server creates and places the pane atomically beside a
split leaf. `--session NAME` opens a new tab in that session, even if it is
empty. Without a placement flag, spawn uses the parent pane's session when
known, or the most recently active session. The new pane's id prints to stdout.
`--satellite NAME` on a hub routes the spawn to that linked machine and prefixes
the id with its host. Does not auto-start a server.

Usage: phux spawn [FLAGS] [COMMAND]…

Arguments:
  [COMMAND]…  Command (and arguments) to run instead of the default shell. Must
              follow `--`: `phux spawn -- htop`.

Flags:
      --satellite <NAME>         Route the spawn to a machine linked to this hub
                                 (a name from `phux host ls --role satellite`).
      --target <TARGET>          Existing local pane beside which to place the
                                 new pane.
      --session <NAME>           Open a new tab in this existing local session.
      --split <SPLIT>            Placement axis: `horizontal` stacks the panes,
                                 `vertical` places them side-by-side (requires
                                 `--target`).
                                 [possible values: horizontal, h, vertical, v]
                                 (default: horizontal)
      --ratio <RATIO>            Fraction of the split retained by TARGET
                                 (requires `--target`).
                                 (default: 0.5)
  -c, --cwd <CWD>                Working directory for the new pane.
      --retain [DURATION]        Keep the pane inspectable after its process
                                 exits, for this long (a bare number is seconds;
                                 bare `--retain`: the server's default), through
                                 `phux resource show` and `wait`. Placed: also
                                 in its layout.
      --idempotency-key <HEX32>  Make the spawn safe to retry: a repeat with the
                                 same key (32 hex digits) and the same request
                                 answers the first pane instead of spawning
                                 another.
      --parent <PANE>            The pane the new one is a child of, folded
                                 under it in lists; `none` for no parent.
                                 Default: the pane this runs in.
      --app <NAME>               Run an application in the new pane instead of a
                                 command, mirrored into documents under the pane
                                 and quit when the pane is killed (as `phux
                                 agent app run NAME`). With `--satellite`, on
                                 that machine.
      --browser [URL]            With `--app`, launch that browser on URL
                                 (default `about:blank`) with a fresh profile
                                 and mirror the page.
      --headless                 With `--app`, keep it off your screen: a
                                 browser draws nothing on screen; on Linux any
                                 other app gets its own headless display.
      --display                  Give the pane a private display (Linux): GUI
                                 apps its command starts open on a headless sway
                                 mirrored from the pane, not on your screen. The
                                 display starts only when an app connects.
      --json                     Print JSON instead of text (`phux help json`).
  -h, --help                     Print help

Global flags:
      --socket <PATH>            Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>             Colour: auto (default), always, never

Examples:
    $ phux spawn -- htop

    $ phux spawn --session work -- htop

    $ phux spawn --target work:1.0 --split vertical -- npm run dev

    $ phux spawn --json -c /tmp
```

## `phux status`

```text
Report the running server: pid, uptime, clients

Whether a server is running and as which pid, since when, its protocol version,
attached clients, sessions, and where its logs live. Does not start a server:
with none running it says so and exits non-zero (`--json` then prints
`{"running": false, ...}`).

Usage: phux status [--json]

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux status

    $ phux status --json

See also: `phux ls` lists the sessions the server holds.
```

## `phux swap-pane`

```text
Swap two panes in a layout

Both selectors must each resolve to exactly one local pane. Split geometry is
preserved and attached clients retain their local focus.

Usage: phux swap-pane [--json] <FIRST> <SECOND>

Arguments:
  <FIRST>   First pane selector.
  <SECOND>  Second pane selector.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux swap-pane work:0.0 work:0.1

    $ phux swap-pane @7 @9
```

## `phux tag`

```text
Read and write pane tags (address them with #tag)

Tags are freeform strings attached to panes. Once a pane is tagged, the `#tag`
selector addresses every pane carrying that tag — e.g. `phux kill #build`, `phux
send-keys #web C-c`. A command that reads one pane (`snapshot`, `wait`) refuses
a tag on several.

Usage: phux tag <SUBCOMMAND>

Commands:
  add   Add one or more tags to each pane a selector resolves to
  ls    List the tags on each pane a selector resolves to [aliases: list]
  rm    Remove one or more tags from each pane a selector resolves to [aliases:
        remove]
  help  Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux tag add @7 build

    $ phux tag ls work

    $ phux tag rm @7 build
```

## `phux tag add`

```text
Add one or more tags to each pane a selector resolves to

Usage: phux tag add [--json] <TARGET> <TAGS>…

Arguments:
  <TARGET>  Target selector.
  <TAGS>…   Tags to add (the leading `#` is optional).

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux tag ls`

```text
List the tags on each pane a selector resolves to

Usage: phux tag ls [--json] <TARGET>

Arguments:
  <TARGET>  Target selector (session, `session:tab`, `@id`, `.`, `#tag`).

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux tag rm`

```text
Remove one or more tags from each pane a selector resolves to

Usage: phux tag rm [--json] <TARGET> <TAGS>…

Arguments:
  <TARGET>  Target selector.
  <TAGS>…   Tags to remove (the leading `#` is optional).

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux take`

```text
Take exclusive input control of a pane for a while

While held, only your input reaches the pane: every connection of the principal
you act as (on the owner socket, every local client) may type, and everyone
else's keystrokes and `send-keys` are locked out. The lease outlives this
command and holds until `--ttl` passes or `phux give`. To hold it only while
attached, use `phux attach --take` or the `take-input` key.

Usage: phux take --ttl <DURATION> [--json] <TARGET>

Arguments:
  <TARGET>  Target selector (resolves to one pane).

Flags:
      --ttl <DURATION>  How long to hold the lease before the server releases
                        it. A bare number is seconds; 1s to 4294967s.
      --json            Print JSON instead of text (`phux help json`).
  -h, --help            Print help

Global flags:
      --socket <PATH>   Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>    Colour: auto (default), always, never

Examples:
    $ phux take --ttl 10m work:1.0

    $ phux take --ttl 300 @7

See also: `phux give` hands control back, and `phux claim` reserves file paths
rather than a pane.
```

## `phux terminal`

```text
Create and place panes from JSON; read creation receipts

Always returns versioned JSON. Creation commits the pane's session, placement,
and launch together; a receipt is not process or task completion.

Usage: phux terminal <SUBCOMMAND>

Commands:
  create     Create, place, and start a pane from one strict JSON intention
  operation  Recover a retained creation receipt without executing or retrying
             anything
  run        Start argv directly in a new pane and wait for that exact execution
  help       Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux terminal run --session work -- cargo test

    $ phux terminal run --session work --timeout 60 -- make check
```

## `phux terminal create`

```text
Create, place, and start a pane from one strict JSON intention

Use `api describe terminal.create` for the complete nested request schema. Argv
runs in a new process, never by typing into an existing shell. The pane and its
finished execution remain until it is removed.

Usage: phux terminal create --request-json <JSON>

Flags:
      --request-json <JSON>  JSON intention containing `idempotency_key`,
                             session and optional argv/cwd/env/name/placement.
  -h, --help                 Print help

Global flags:
      --socket <PATH>        Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>         Colour: auto (default), always, never
```

## `phux terminal operation`

```text
Recover a retained creation receipt without executing or retrying anything

A missing receipt means unknown, not that the original request was refused.

Usage: phux terminal operation <FLAGS>

Flags:
      --session <KEY>            Original full durable destination session key.
      --idempotency-key <HEX32>  Same key supplied to terminal create.
      --remote <HOST>            Read the receipt on a registered remote owner.
  -h, --help                     Print help

Global flags:
      --socket <PATH>            Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>             Colour: auto (default), always, never
```

## `phux terminal run`

```text
Start argv directly in a new pane and wait for that exact execution

No shell input and no focus selection. Waits by default. Prints a JSON result,
then returns the child's exit status (128 plus signal if signaled). The JSON
result distinguishes a child exit from a phux timeout, failed launch, or unknown
outcome.

Usage: phux terminal run <FLAGS> [ARGV]…

Arguments:
  [ARGV]…  Program and literal arguments. Use `--` before the program.

Flags:
      --session <KEY_OR_NAME>    Full durable session key (with optional ^), or
                                 an exact session name.
      --remote <HOST>            Use a registered remote owner instead of the
                                 local socket.
  -c, --cwd <DIR>                Absolute directory on the owner. Defaults to
                                 the session's recorded directory.
      --timeout <DURATION>       Bound the wait after the creation receipt, from
                                 1s to 1h. A bare number is seconds.
                                 (default: 10m)
      --idempotency-key <HEX32>  Caller-generated operation key, or one
                                 generated and returned by phux.
  -h, --help                     Print help

Global flags:
      --socket <PATH>            Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>             Colour: auto (default), always, never
```

## `phux terminfo`

```text
Install xterm-phux, the terminfo entry for panes

xterm-phux tells programs what a pane can draw beyond xterm-256color: styled and
coloured underlines, synchronized output, cursor shapes and true colour. With
`defaults.term = "auto"` (the default) new panes use it once `setup` has
installed it, and xterm-256color until then.

Usage: phux terminfo <SUBCOMMAND>

Commands:
  host    Install xterm-phux on another machine over ssh
  setup   Install xterm-phux in ~/.terminfo and write the ssh guard
  show    Print the xterm-phux terminfo source
  status  Report which TERM a new pane gets, and why
  help    Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux terminfo setup

    $ phux terminfo status --json

    $ phux terminfo host mini
```

## `phux terminfo host`

```text
Install xterm-phux on another machine over ssh

DESTINATION is a registered machine's name (`phux host ls`) or anything ssh
accepts. The source is piped to `tic` there, into that user's ~/.terminfo.

Usage: phux terminfo host [--json] <DESTINATION>

Arguments:
  <DESTINATION>  The machine's name or ssh destination.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux terminfo setup`

```text
Install xterm-phux in ~/.terminfo and write the ssh guard

Compiles the entry with `tic`, so new panes get TERM=xterm-phux. A host you ssh
to without the entry cannot describe that TERM; source the guard it writes
(`ssh-term.sh` beside your config) from your shell's startup file, and ssh from
a pane sends xterm-256color instead. `phux terminfo host` installs the entry on
a host.

Usage: phux terminfo setup [--json]

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux terminfo show`

```text
Print the xterm-phux terminfo source

Usage: phux terminfo show

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux terminfo status`

```text
Report which TERM a new pane gets, and why

Usage: phux terminfo status [--json]

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux theme`

```text
Install, list, and select colour themes

A theme is a directory holding an Omarchy-schema `colors.toml`. Installed themes
live under the phux data dir; enabled plugins may contribute more. `set` edits
`[theme] name` in your config and signals attached clients to repaint;
everything else is local.

Usage: phux theme <SUBCOMMAND>

Commands:
  install  Install a theme from a git URL or a local directory
  list     List installed and plugin-provided themes; `*` marks the selected one
           [aliases: ls]
  remove   Remove an installed theme by name [aliases: rm]
  set      Select a theme: write `[theme] name` (or `file`) and signal a reload
  show     Show a theme's resolved colours, or the selected theme's when NAME is
           omitted
  help     Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux theme list

    $ phux theme set tokyo-night

    $ phux theme show
```

## `phux theme install`

```text
Install a theme from a git URL or a local directory

SOURCE is cloned with the system `git` (or copied) into the managed theme
directory (`$XDG_DATA_HOME/phux/themes`, else `~/.local/share/phux/themes`) and
must hold `colors.toml` at its root. A local file is converted: an `OpenCode`
theme (`.json`, the terminal or the desktop kind), else a Ghostty theme. An
`OpenCode` theme that draws both modes also installs `NAME-light`. Installing
the same name again replaces it. Nothing in a theme is executed.

Usage: phux theme install [--json] <SOURCE>

Arguments:
  <SOURCE>  Git URL, local theme directory, or Ghostty or `OpenCode` theme file.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux theme list`

```text
List installed and plugin-provided themes; `*` marks the selected one

Usage: phux theme list [--json]

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux theme remove`

```text
Remove an installed theme by name

A plugin-provided theme is refused here: disable the plugin instead.

Usage: phux theme remove [--json] <NAME>

Arguments:
  <NAME>  Catalog name.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux theme set`

```text
Select a theme: write `[theme] name` (or `file`) and signal a reload

With NAME, the catalog entry must exist and load. With `--file`, any
`colors.toml` path is accepted (`~/` expands). The other key is removed so
exactly one selects.

Usage: phux theme set [--file <PATH>] [--json] [NAME]

Arguments:
  [NAME]  Catalog name (see `phux theme list`).

Flags:
      --file <PATH>    A `colors.toml` to follow instead of a catalog name.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux theme show`

```text
Show a theme's resolved colours, or the selected theme's when NAME is omitted

Prints the mode, every semantic colour after the fallback cascade, the
palette-0..15 mapping, and the foreground-on-background contrast ratio.

Usage: phux theme show [--json] [NAME]

Arguments:
  [NAME]  Catalog name. Omit for the theme `config.toml` selects.

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux unlock`

```text
Unlock a tab so it can be closed again

`TAB` is `SESSION:N` (0-based) or `SESSION:NAME`, as for `phux lock`.

Usage: phux unlock [--json] [--remote <HOST>] <TAB>

Arguments:
  <TAB>  The tab: `SESSION:N` or `SESSION:NAME`.

Flags:
      --json           Print JSON instead of text (`phux help json`).
      --remote <HOST>  Use the server on another machine (`phux help remote`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux unlock work:1

    $ phux unlock work:editor
```

## `phux update`

```text
Download and install a phux release

Updates phux on the selected channel, and on `blood` the Phux Blood app that was
installed with it. No other desktop app is touched. Downloads the release
archive for this platform, verifies its published checksum, replaces the
binaries atomically, and asks a running server to re-exec so live panes survive.
Use `phux version` to compare the client and running server. Their protocol
majors must match; their package versions can differ.

phux updates only installs it maintains: a release archive unpacked into
$PHUX_INSTALL_DIR, ~/.local/bin, ~/bin, /usr/local/bin, or /opt/phux/bin. For a
Homebrew, Cargo, or Nix install it prints the native command instead.
`--rollback` puts the previous binaries back.

Usage: phux update [FLAGS]

Flags:
      --check                 Report the current and latest release and the
                              install source, then stop. Changes nothing and
                              never downloads an archive.
      --dry-run               Do everything except the replacement: resolve,
                              download, and verify the checksum, then report
                              what would have been installed.
      --version <TAG>         Install this release tag instead of the latest
                              one. Accepts any tag from the releases page,
                              including an older one (a downgrade). Stable-only:
                              omit this when following `--channel next` or
                              `blood`.
      --channel <CHANNEL>     Follow the saved channel, or this build's channel
                              if none is saved. `stable` (also `latest`) selects
                              numbered releases (`vX.Y.Z`). `next` tracks green
                              `main` via the moving prerelease, and `blood` the
                              same for phux on the Blood terminal engine and UI.
                              `lts` follows the promoted long-term-support
                              release.
                              [possible values: stable, next, blood, lts]
      --rollback              Restore the binaries saved by the previous `phux
                              update`.
      --no-restart            Replace the binaries but do not ask a running
                              server to re-exec. Live panes keep the old image
                              until the server is upgraded or restarted.
      --close-agent-sessions  When the running server is too old to hand off
                              while agent sessions exist, close them and retry
                              without asking (see `phux upgrade
                              --close-agent-sessions`). Panes and agent
                              processes keep running.
      --json                  Print JSON instead of text (`phux help json`).
  -h, --help                  Print help

Global flags:
      --socket <PATH>         Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>          Colour: auto (default), always, never

Examples:
    $ phux update --check

    $ phux update

    $ phux update --channel next

    $ phux update --rollback

See also: `phux upgrade` hands the running server to a binary that is already
installed.
```

## `phux upgrade`

```text
Switch the running server to the installed binary

Asks the server to snapshot every pane, re-exec the on-disk binary, and take its
running panes back. Clients briefly disconnect and reconnect. Use `phux update`
to download and install a new release. A refusal the server marks as a passing
race is retried for about five seconds.

Usage: phux upgrade [FLAGS]

Flags:
      --all                   Upgrade every server of yours that runs from this
                              installation: those of phux 1.x and 2.0, and of
                              each profile. One on a socket elsewhere is found
                              only when `--socket` names it.
      --close-agent-sessions  When an older server refuses because agent
                              sessions exist, close them and retry without
                              asking. Panes and agent processes keep running.
      --json                  Print JSON instead of text (`phux help json`).
  -h, --help                  Print help

Global flags:
      --socket <PATH>         Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>          Colour: auto (default), always, never

Examples:
    $ phux upgrade

    $ phux upgrade --close-agent-sessions

See also: `phux update` downloads a new release and upgrades the server for you.
```

## `phux upload`

```text
Upload a local file without attaching or submitting input

The file is read from this client's filesystem, not the pane's working
directory. Prints the path it landed at on the machine that runs the pane, which
may be another machine. Does not attach, resize, paste, or submit input, and
never pairs over ssh. --json prints the receipt for completed, refused, or
unknown outcomes. Refused and unknown exit nonzero: do not blindly retry.

Usage: phux upload [FLAGS] <TARGET> <FILE>

Arguments:
  <TARGET>  Target selector: session, session:tab.pane, @id, or `.`.
  <FILE>    File on this client's filesystem.

Flags:
      --extension <EXTENSION>  Override the inferred extension (1–16 ASCII
                               alphanumeric characters).
      --timeout <DURATION>     Overall deadline, from 1s to 1h. A bare number is
                               seconds.
                               (default: 60s)
      --json                   Print JSON instead of text (`phux help json`).
      --remote <HOST>          Use the server on another machine (`phux help
                               remote`).
  -h, --help                   Print help

Global flags:
      --socket <PATH>          Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>           Colour: auto (default), always, never

Examples:
    $ phux upload @7 ./screenshot.png

    $ phux upload --json work:1.0 notes.md

See also: `phux download` fetches a file from the server, `phux cp` copies one
between machines, and `phux share` syncs a folder.
```

## `phux version`

```text
Show this client's and the server's versions

Prints the package and protocol versions of this `phux` and of the server it
reaches (`--remote HOST`: that host's). Without a server it prints the client's
lines and exits 1. Does not start a server.

Usage: phux version [--json] [--remote <HOST>]

Flags:
      --json           Print JSON instead of text (`phux help json`).
      --remote <HOST>  Use the server on another machine (`phux help remote`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux version

    $ phux version --json

    $ phux version --remote mini
```

## `phux wait`

```text
Block until a pane meets a condition

Polls the side-effect-free screen read, so it needs no shell integration. Exits
0 when the condition is met and 124 when `--timeout` expires first. Omit TARGET
for the most-recently-focused session. Soft-wrapped rows are joined before
matching.

A TARGET naming an accessibility tree or a text document by `@N` or `^key` waits
on its text instead and needs `--until` or `--regex`; a binary document or a
surface is refused (exit 2), and a document that closes before it matches exits
1.

A bare `--tail` reads the next word as N, so spell N out when TARGET follows it.

Usage: phux wait [FLAGS] [TARGET]

Arguments:
  [TARGET]  Target selector. Omit for the most-recently-focused session.

Flags:
      --until <TEXT>        Succeed once any line contains this substring,
                            including the echo of a command you just typed
                            unless `--output-only` is given.
      --regex <PATTERN>     Succeed once any single line matches this Rust
                            regular expression. An invalid pattern is a usage
                            error (exit 2).
      --tail [N]            Match only within the last N lines with content,
                            reading that much history. Bare `--tail` uses 80;
                            `--tail 0` uses all retained history, capped at
                            10000. Without it, only the viewport is read.
      --output-only         Ignore lines the shell marked as your own typed
                            input. Needs a shell that marks its prompts (`phux
                            config shell-integration`); with none, nothing is
                            filtered and phux says so on stderr.
      --idle <DURATION>     Succeed once the matched lines hold still for this
                            long. A bare number is milliseconds. Default when
                            neither `--until` nor `--regex` is given.
      --timeout <DURATION>  Give up after this long (exit 124), counted from the
                            start of the command. A bare number is seconds. The
                            first read always gets at least 2s, so 0 checks the
                            condition once. Default: wait forever.
      --json                Print JSON instead of text (`phux help json`).
  -h, --help                Print help

Global flags:
      --socket <PATH>       Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>        Colour: auto (default), always, never

Examples:
    $ phux wait --until "BUILD SUCCESSFUL" build

    $ phux wait --regex "test result: (ok|FAILED)" --output-only build

    $ phux wait --idle 750 repl
```

## `phux watch`

```text
Stream a pane's events as they happen

Subscribes to the server's event stream and prints one event per line (one JSON
object with `--json`). The subscription neither attaches nor resizes the pane.
Omit TARGET for the most-recently-focused session.

`--all` follows the whole server instead: every pane's events, and sessions and
panes being created, renamed, moved and removed. Each line names its pane, or
`server` for a server-wide event.

With no bounds the stream runs until EOF or Ctrl-C. `--until EVENT` prints the
first matching event and exits 0; `--timeout DURATION` exits 124; a stream the
server closes before an `--until` event exits 1.

See also: `phux wait` blocks on a pane's screen, and `phux on` runs a command
for each event.

Usage: phux watch [FLAGS] [TARGET]

Arguments:
  [TARGET]  Target selector. Omit for the most-recently-focused session.

Flags:
      --all                 Follow every pane and session on the server instead
                            of one pane.
      --until <EVENT>       Exit 0 as soon as an event with this name arrives.
                            Repeatable. The names are the ones this stream
                            prints, such as `agent_state`, `asked`, `bell`,
                            `command_finished`, `idle`, and `pane_closed`.
                            Server-wide events such as `session_created` and
                            `session_renamed` need `--all`. An unrecognized
                            name, or a server-wide one without `--all`, is a
                            usage error (exit 2).
      --timeout <DURATION>  Give up after this long (exit 124). A bare number is
                            seconds. Subscribing always gets at least 2s.
                            Default: stream until Ctrl-C (exit 0); a server that
                            stops or restarts ends the watch with exit 1.
      --after <CURSOR>      Resume from the cursor a previous run printed as its
                            last stderr line: events the server still holds
                            since then are replayed first.
      --json                Print JSON instead of text (`phux help json`).
  -h, --help                Print help

Global flags:
      --socket <PATH>       Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>        Colour: auto (default), always, never

Examples:
    $ phux watch build

    $ phux watch --json work:1.0

    $ phux watch --until asked --timeout 120 reviewer

    $ phux watch --all --json | jq -c 'select(.event == "asked")'
```

## `phux whoami`

```text
Report who this connection is to the server

Prints the principal and credential id, the auth route, the peer uid, the OS
user and host the server runs as (also the user every pane runs as), and the
server's version. With `--remote HOST` it reports what that dial authenticated
as there. Does not start a server.

Usage: phux whoami [--json] [--remote <HOST>]

Flags:
      --json           Print JSON instead of text (`phux help json`).
      --remote <HOST>  Use the server on another machine (`phux help remote`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux whoami

    $ phux whoami --remote mini
```

## `phux workload`

```text
Manage the mTLS workload authority

The workload CA and the registry of client credentials it admits over mutual
TLS. These verbs write the state directory directly and never contact a server;
a running server applies each change on its next connection.

Usage: phux workload [--json] <SUBCOMMAND>

Commands:
  add-key        Enroll a client certificate, or sign a CSR into one
  authority      Print the workload CA fingerprint
  grant          Add one scope grant to an enrolled credential, without
                 re-pairing
  list           List enrolled credentials
  repair-paired  Restore full control to a device enrolled with the old pairing
                 ceiling
  revoke         Revoke a credential: new connections are refused and live ones
                 end
  sync-managed   Replace an organization's managed credentials with one document
  ungrant        Remove one scope grant from an enrolled credential
  help           Print this message or the help of the given subcommand(s)

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux workload list

    $ phux workload authority --init

    $ phux workload --json list
```

## `phux workload add-key`

```text
Enroll a client certificate, or sign a CSR into one

Reads one PEM client certificate issued by this authority, or one PEM
certificate signing request, from stdin or from `--file`. Key material is never
taken from the command line, and input that contains a private key is refused. A
CSR is signed into a client certificate written to the new file `--cert-out`
names, or printed with `--cert-stdout`.

Usage: phux workload add-key [FLAGS]

Flags:
      --file <PATH>              Read the certificate or CSR from this file
                                 instead of stdin.
      --scope <VERBS@SELECTOR>   Scope ceiling as
                                 `<verb>[,<verb>...]@<selector>`, where a verb
                                 is inventory, observe, create, bind, input,
                                 signal, organize, terminate, or `*`, and a
                                 selector is global, host, host:NAME,
                                 session:KEY, or resource:KEY (a record's full
                                 26-character key, the `key` of a `phux ls
                                 --json` row; a session or pane number is not a
                                 lasting name, so `group:ID` and `terminal:ID`
                                 are refused), or a control class: `page`,
                                 `window`, `display`, alone or as CLASS:HOST,
                                 the only selectors besides resource:KEY that
                                 let input reach a mirrored page, window or
                                 display, or let observe watch a mirrored window
                                 or display. A human device enrolled with the
                                 full-control pairing ceiling also gets
                                 `observe@display` and `observe@window`.
                                 Repeatable; at least one is required.
      --expires-in <DURATION>    How long until the credential expires, from 1m
                                 to 20 years (7300d). A bare number is seconds.
                                 (default: 90d)
      --cert-out <PATH>          New file to write the certificate issued for a
                                 CSR to. A CSR needs this or `--cert-stdout`;
                                 never overwrites an existing file.
      --cert-stdout              Print the certificate chain issued for a CSR
                                 (leaf, then the CA) on stdout instead of
                                 writing a file: as PEM, or as the
                                 `certificate_chain` field of the `--json`
                                 document. This is how `phux host add` enrolls
                                 over ssh; the chain is public.
      --replace <CREDENTIAL_ID>  Revoke this credential (`sha256:...`) in the
                                 same registry write that enrolls the new one,
                                 so a re-enrolled client never holds two live
                                 credentials. One the registry does not hold is
                                 ignored.
      --principal <PRINCIPAL>    Who the credential is for: `human` (a device a
                                 person uses) or `automation`. Decides
                                 input-lease precedence, never scope. Omitted,
                                 the legacy six-verb pairing ceiling infers a
                                 person's device; other ceilings infer
                                 automation. Pairing records `human` explicitly.
                                 This flag never adds permissions.
                                 [possible values: human, automation]
  -h, --help                     Print help

Global flags:
      --socket <PATH>            Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>             Colour: auto (default), always, never
      --json                     Print JSON instead of text (`phux help json`).
```

## `phux workload authority`

```text
Print the workload CA fingerprint

Prints only the `sha256:` fingerprint clients pin. `--init` creates the CA first
when none exists; an existing CA is never replaced. `--rotate` replaces it with
a new CA and re-issues the server certificate under it: every client then
refuses this server, naming both fingerprints, until it re-pairs.

Usage: phux workload authority [--init] [--rotate]

Flags:
      --init           Create the CA if it does not exist yet.
      --rotate         Replace the CA with a new one and re-issue the server
                       certificate under it. Every client must re-pair, and
                       every workload credential re-enroll; the replaced files
                       are kept beside the new ones as `*.retired-<unix>`.
                       Restart the server to present it.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
      --json           Print JSON instead of text (`phux help json`).
```

## `phux workload grant`

```text
Add one scope grant to an enrolled credential, without re-pairing

The scope is `<verb>[,<verb>...]@<selector>`, as `add-key --scope` takes it,
plus the control selectors `page`, `window`, `display` and `page:HOST`,
`window:HOST`, `display:HOST`: `input@display` lets the device type and click on
this machine's mirrored screens, and `observe@display` lets it watch them, which
no terminal grant does. Prints what the grant lets the device do. The device
gets it at its next connection.

Usage: phux workload grant <CREDENTIAL_ID> <VERBS@SELECTOR>

Arguments:
  <CREDENTIAL_ID>   The credential's `sha256:...` id from `phux workload list`.
  <VERBS@SELECTOR>  The grant, e.g. `observe@display` or
                    `input@window:powerhouse-1`.

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
      --json           Print JSON instead of text (`phux help json`).
```

## `phux workload list`

```text
List enrolled credentials

Usage: phux workload list [--public-keys]

Flags:
      --public-keys    Also print each credential's public key (hex DER).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
      --json           Print JSON instead of text (`phux help json`).
```

## `phux workload repair-paired`

```text
Restore full control to a device enrolled with the old pairing ceiling

Adds organize and terminate only to the named active human device whose ceiling
is exactly the legacy full-control pairing grant. Custom scopes, automation,
expired and revoked credentials are refused. Keeps its key and expiry; no
re-pair or server restart is needed. Reconnect the device afterwards to use the
new permissions. Repeating this for an already repaired device changes nothing.

Usage: phux workload repair-paired <CREDENTIAL_ID>

Arguments:
  <CREDENTIAL_ID>  The device's `sha256:...` id from `phux workload list`.

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
      --json           Print JSON instead of text (`phux help json`).
```

## `phux workload revoke`

```text
Revoke a credential: new connections are refused and live ones end

A running server observes the registry write and closes every connection the
credential admitted; no restart is needed. `phux pair revoke` accepts the same
`sha256:` ids. A linked machine's credential ends its link to this hub. A
`t-...` ticket id withdraws an enrollment code nobody has used yet.

Usage: phux workload revoke <CREDENTIAL_ID>

Arguments:
  <CREDENTIAL_ID>  Credential id (`sha256:...`) printed by `add-key` or `list`,
                   or an unspent enrollment ticket (`t-...`) printed by `phux
                   pair --enroll` or `phux host ticket`.

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
      --json           Print JSON instead of text (`phux help json`).
```

## `phux workload sync-managed`

```text
Replace an organization's managed credentials with one document

Reads `{"v":1,"org":NAME,"roots":[PEM CA...],"credentials":[...]}` from FILE, or
stdin when FILE is `-` or omitted. Each credential is a PEM `certificate` that
chains to one of `roots`, `scopes` as `add-key --scope` takes them, a
`principal` (`human` or `automation`), and an optional `subject` and RFC 3339
`expires_at` (clamped to the certificate's expiry). Every credential this
organization managed before is replaced; others are untouched. A removed
credential's live connections end. A managed credential connects without a
pairing token, so only feed this a document from a control plane you trust.

Usage: phux workload sync-managed --org <NAME> [FILE]

Arguments:
  [FILE]  The document, or `-` for stdin (the default).

Flags:
      --org <NAME>     The organization: 1 to 63 of a-z, 0-9, and `-`; must
                       match the document's `org`.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
      --json           Print JSON instead of text (`phux help json`).
```

## `phux workload ungrant`

```text
Remove one scope grant from an enrolled credential

Removes every scope equal to the one given. A running server ends the device's
live connections that relied on it; the device reconnects with what remains. The
last scope cannot be removed: revoke the credential instead.

Usage: phux workload ungrant <CREDENTIAL_ID> <VERBS@SELECTOR>

Arguments:
  <CREDENTIAL_ID>   The credential's `sha256:...` id from `phux workload list`.
  <VERBS@SELECTOR>  The grant to remove, as `phux workload list` prints it.

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
      --json           Print JSON instead of text (`phux help json`).
```

## `phux worktree`

```text
Manage git worktrees and their bound sessions

A worktree's session is the one made in its directory, whatever it is called
now. A new one is named after the directory; phux stores no worktree state.

Usage: phux worktree <SUBCOMMAND>

Commands:
  list    List the repository's worktrees and their bound sessions [aliases: ls]
  new     Create a worktree and a session rooted in it
  open    Open the session bound to an existing worktree, creating it if absent
  remove  Remove a worktree, killing the session bound to it first [aliases: rm]
  help    Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never

Examples:
    $ phux worktree new feature/login

    $ phux worktree list

    $ phux worktree open feature/login
```

## `phux worktree list`

```text
List the repository's worktrees and their bound sessions

The `bound` column reads `live` when a session by the derived name exists, `-`
when it does not, and `?` when no server is running — "no server" and "no
session" are different facts.

Usage: phux worktree list [--json] [PATH]

Arguments:
  [PATH]  Path inside the repository or worktree to list from.
          (default: .)

Flags:
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux worktree new`

```text
Create a worktree and a session rooted in it

An existing local branch is checked out; a missing one is created, from `--from`
when given and from the current HEAD otherwise. The worktree lands beside the
repository as `<repo>-<branch>` unless `--path` says otherwise.

Usage: phux worktree new [FLAGS] <BRANCH> [COMMAND]…

Arguments:
  <BRANCH>    Branch to check out, or to create when it does not exist.
  [COMMAND]…  Command to run in the new session instead of the default shell.

Flags:
      --path <PATH>     Where to put the worktree. Defaults to a sibling of the
                        repo.
      --from <REF>      Start point for a newly created branch (default: current
                        HEAD).
  -s, --session <NAME>  Session name, overriding the name derived from the path.
      --repo <PATH>     Path inside the repository the worktree belongs to.
                        (default: .)
      --attach          Attach to the new session instead of creating it
                        headlessly.
      --json            Print JSON instead of text (`phux help json`).
  -h, --help            Print help

Global flags:
      --socket <PATH>   Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>    Colour: auto (default), always, never
```

## `phux worktree open`

```text
Open the session bound to an existing worktree, creating it if absent

Idempotent: an already-live session is reported and left alone, so scripts and
keybindings can call this without checking first. Refuses when a session made in
another directory has the worktree's name.

Usage: phux worktree open [FLAGS] <TARGET>

Arguments:
  <TARGET>  Worktree path, branch, or derived session name.

Flags:
      --repo <PATH>    Path inside the repository the worktree belongs to.
                       (default: .)
      --attach         Attach to the session instead of only reporting its name.
      --json           Print JSON instead of text (`phux help json`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>   Colour: auto (default), always, never
```

## `phux worktree remove`

```text
Remove a worktree, killing the session bound to it first

The session is killed before git runs, because a shell sitting in the directory
holds it open. A session of the same name made elsewhere is left running.
Refuses the worktree you are standing in, and one with several sessions. Also
refuses to end a session that `phux worktree` did not make and that has another
name (`--end-session`), to lose uncommitted work (`--discard-changes`), and to
leave a session that may be the worktree's own.

Usage: phux worktree remove [FLAGS] <TARGET>

Arguments:
  <TARGET>  Worktree path, branch, or derived session name.

Flags:
      --end-session      End the session made there, whatever its name and
                         whoever made it.
      --discard-changes  Remove it although it has uncommitted or untracked
                         files.
      --force            Both of these, and leave a session that may be its own
                         running.
      --repo <PATH>      Path inside the repository the worktree belongs to.
                         (default: .)
      --json             Print JSON instead of text (`phux help json`).
  -h, --help             Print help

Global flags:
      --socket <PATH>    Server socket (default: `$PHUX_SOCKET`)
      --color <WHEN>     Colour: auto (default), always, never
```
