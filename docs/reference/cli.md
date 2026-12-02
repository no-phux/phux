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
  kill          Kill a session, group, pane, or the server
  detach        Detach clients from a session
  native        Run one terminal in a native emulator window
  rename        Rename a session or a pane
  lock          Lock a tab against closing
  project       Open a project session from a trusted recipe [aliases: p]
  unlock        Unlock a tab so it can be closed again
  rm            Remove a stopped pane, or delete an empty session
  relaunch      Start a stopped pane again
  restore       Relaunch every pane a server restart ended
  organize      Put every pane in the session it belongs in

Panes:
  spawn         Create a pane without attaching
  snapshot      Read a pane's screen, or a document, as text or JSON
  send-keys     Send keys to a pane
  paste         Paste text into a pane
  run           Run a command in a pane and capture its exit code
  upload        Upload a local file without attaching or submitting input
  wait          Block until a pane meets a condition
  watch         Stream a pane's events as they happen
  on            Run a local command on each matching live pane event
  resize        Set a pane's grid size
  tag           Read and write pane tags (address them with #tag)
  insert-pane   Insert an existing pane into a layout
  mv            Move a pane into another session, or beside another pane
  swap-pane     Swap two panes in a layout
  terminal      Create and place terminals; inspect creation receipts
  resource      Inspect a resource or wait for its process to exit
  slot          Keep several panes in one layout slot, as tabs
  git           Read the Git checkout a pane is in
  open-url      Ask to open a link on your own machine

Agents:
  agent         See and drive the agents running in panes
  launch        Start an agent integration in a new pane
  ask           Report that an agent is waiting on a human
  pick          Offer a list in the attached client and print the choice
  take          Take exclusive input control of a pane
  give          Give back input control taken with `take`
  signal        Send a signal to a pane's process group
  mission       Track tasks in the local work store
  chat          Talk with a friend or agent over native phux mail
  mail          Send, read, and acknowledge mail between agents
  claim         Claim paths so other agents leave them alone
  notify        Post a note for a pane, shown as a toast
  notify-mode   Mute or unmute a pane's notifications
  seen          Mark a pane seen on every client
  approvals     List actions held for approval
  approve       Approve a held action
  deny          Deny a held action
  credentials   Use 1Password credentials with one-time approval

Machines:
  host          Add and manage the machines phux reaches [aliases: machine]
  server        Run a server in the foreground
  service       Keep a server running across logout and reboot
  pair          Mint, rotate, revoke, list, or prune remote credentials
  relay         Run a relay, enroll routes, or connect a server to one
  workload      Manage the mTLS workload authority
  cp            Copy one file between hosts
  download      Download a file from a server or one of its satellites
  forward       Forward ports or your ssh-agent to or from the server
  share         Read and write a share, or mint and revoke a grant

Maintain:
  status        Report the running server: pid, uptime, clients
  doctor        Diagnose the install: config, socket, server
  logs          Show where the logs live, or tail one
  report        Capture or list local bug reports [aliases: bug]
  config        Inspect, scaffold, and reload the config file
  migrate       Have your coding agent bring your terminal keys into phux
  plugin        Manage plugin manifests in the config
  update        Update phux, keeping sessions alive
  upgrade       Hot-swap the running server to the installed binary
  channel       Show or switch the release channel
  audit         Read and verify this host's signed audit log
  theme         Install, list, and select colour themes
  omarchy       Fit phux into an Omarchy desktop

More:
  rec           Record a pane to a cast, GIF, or APNG
  play          Play a recording back as a live pane
  perf          Show the server's performance telemetry
  version       Show this client's and the server's versions
  whoami        Report who this connection is to the server
  runtime-info  Inspect this binary's protocol and capabilities
  api           Discover and call this server's public operations
  archive       Export sessions to an archive file, or import one
  worktree      Manage git worktrees and their bound sessions
  mcp           Run the bundled MCP stdio adapter
  skill         Print the agent skill this binary ships with
  completion    Print a shell completion script
  man           Print the phux(1) manual page

Flags:
      --rec <PATH>            Record this session (.cast, .gif, or .apng)
      --rec-format <FMT>      Recording format, overriding PATH's extension
                              [possible values: cast, gif, apng]
      --socket <PATH>         Server socket to dial (default: `$PHUX_SOCKET`)
      --skill [SCOPE]         Print agent guidance and exit
                              [possible values: quick, agent, terminal, full]
      --remote <[USER@]HOST>  Attach to a phux server on another machine
      --capabilities          Print machine-readable capabilities (with --json)
  -h, --help                  Print help
  -V, --version               Print version

Learn more:
  phux <command> --help    Flags and examples for one command
  phux help targets        How TARGET names sessions, groups, panes, agents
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
  doc               Read, follow, and produce a pane's typed document
  emit              Append one record to a pane's agent session
  explain           Explain the evidence behind one pane's state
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
  start             Start an agent INSIDE an existing shell pane, and return
                    when it is ready for input
  stats             Show each pane's agent work: tasks finished and time spent
                    working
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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent answer`

```text
Answer a pane's pending agent question by validated choice

The `asked` event carries the question AND the suggestions the asking agent
itself published, so an orchestrator can reply with a string the agent named
instead of a blind keystroke. That is the contract: the bytes phux types are
always one of the agent's own published answers, unless you pass
`--allow-unlisted`.

`--id` is required, and the pane must still be asking that exact question.
Answering one the agent already moved past would type into whatever is on screen
now, which is the failure this verb exists to prevent — so a stale id, an
unidentified ask, and a pane that is not asking at all are all refusals with
nothing written.

The answer rides one acknowledged, idempotent input batch: a trusted paste
followed by Enter, written and confirmed as a single operation.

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
      --json            Emit machine-readable JSON instead of the one-line
                        confirmation.
  -h, --help            Print help

Global flags:
      --socket <PATH>   Server socket to dial (default: `$PHUX_SOCKET`)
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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --browser [URL]     Launch the browser NAME with a fresh profile and a
                          debugging port, open URL (default `about:blank`), and
                          mirror the page.
      --headless          Run the browser with no window on screen.
      --interval <MS>     Milliseconds between captures and tree reads (each
                          mirror's default when absent).
      --format <FORMAT>   Frame encoding: jpeg by default for a page mirror, png
                          for a window or display mirror. JPEG frames are
                          several times smaller; viewers older than JPEG support
                          (desktop before 0.57.0, Rune before 0.1.0-alpha.17)
                          show them as invalid.
                          [possible values: png, jpeg]
      --quality <Q>       JPEG quality, 1 to 100 (default 70).
      --max-width <PX>    Scale frames down to at most this many pixels wide.
      --dry-run           Print what would be launched and exit, launching
                          nothing.
      --pane <PANE>       The pane the documents bind to; this process's own
                          pane when absent.
      --parent-pid <PID>  Quit the app and exit once this process is gone, as
                          the app that launched the helper passes its own.
  -h, --help              Print help

Global flags:
      --socket <PATH>     Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent clear`

```text
Clear a pane's declared agent identity

Deletes the agent record, then reads it back. Exits 1
(`agent_record_unconfirmed`) when a record is still there or the server refused
the read.

Usage: phux agent clear [--json] [TARGET]

Arguments:
  [TARGET]  Target selector (resolves to one pane). Omit for the focused pane.

Flags:
      --json           Print the confirmed `{schema_version, action, terminal,
                       record}` document; failures are one JSON error line on
                       stderr.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent doc folder`

```text
Keep a directory listed as a Markdown document, refreshed on change

A `navigate` intent opens a subdirectory.

Usage: phux agent doc folder [FLAGS] <PATH>

Arguments:
  <PATH>  The directory.

Flags:
      --name <NAME>      A name for the document; the directory's name when
                         absent.
      --pane <PANE>      The parent pane; this process's own pane when absent.
      --interval <SECS>  Seconds between rereads (default 2).
  -h, --help             Print help

Global flags:
      --socket <PATH>    Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent doc follow`

```text
Write every document as it arrives

Usage: phux agent doc follow [FLAGS] <TARGET>

Arguments:
  <TARGET>  The document resource.

Flags:
      --out <PATH>      Where each document goes, replacing the file; stdout
                        when absent.
      --timeout <SECS>  Give up after this many seconds.
      --json
  -h, --help            Print help

Global flags:
      --socket <PATH>   Server socket to dial (default: `$PHUX_SOCKET`)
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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --json
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent doc publish`

```text
Replace the document from a file, or stdin

Usage: phux agent doc publish [--file <PATH>] [--json] <TARGET>

Arguments:
  <TARGET>  The document resource.

Flags:
      --file <PATH>    The document; stdin when absent.
      --json
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --json
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent emit`

```text
Append one record to a pane's agent session

The record is one `AgentEventsJsonlV1` line: `--type` from the closed set
(`session_start`, `prompt`, `tool_start`, `tool_end`, `notification`, `ask`,
`stop`, `session_end`, `state`, `provider_raw`) and `--data`, a JSON object. The
server stamps `seq` and `ts_ms` and derives the agent's lifecycle state from the
stream (`prompt` / `tool_start` -> working, `ask` -> blocked, `stop` -> done,
`session_end` -> retract). Any local connection (this machine's socket or
localhost) may append, not only the one that opened the session; a remote peer
is refused with `not_producer`. Nothing is written on a refusal. Prints nothing
on success.

Usage: phux agent emit <FLAGS> <TARGET>

Arguments:
  <TARGET>  The session: its resource id, the pane hosting it, or `%name`.

Flags:
      --type <T>       Record type, one of the closed `AgentEventsJsonlV1` set.
                       A type outside it is refused as `record_invalid`, with
                       nothing written.
      --data <JSON>    Record payload: a JSON object inline, or `-` to read it
                       from stdin. `{}` when omitted.
      --json           Emit the stamped record header as JSON instead of staying
                       quiet.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent explain`

```text
Explain the evidence behind one pane's state

With `--file` this runs OFFLINE: it evaluates the compiled detection manifests
against a captured screen and contacts no server at all. That is the mode for
authoring and debugging a manifest, because it prints the text every region
resolved to on that screen — a rule scoped to a region that comes back empty can
never match, and nothing else makes that visible (the detector fails safe to
`idle`, silently).

The capture is `phux snapshot --json` output or a plain text screen, one
viewport row per line; `-` reads stdin. A JSON capture carries the pane's OSC
title; a text one does not, so pass `--title` to exercise title-scoped rules
against it (or to override the captured title).

Usage: phux agent explain [FLAGS] [TARGET]

Arguments:
  [TARGET]  Target selector (resolves to one pane). Omit for the focused pane.
            Not used in offline (`--file`) mode.

Flags:
      --json             Emit machine-readable JSON instead of the table.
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
      --socket <PATH>    Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent install-claude`

```text
Make plain `claude` launch inside phux and declare its identity

Usage: phux agent install-claude [--shell <SHELL>] [--real <PATH>]

Flags:
      --shell <SHELL>  Shell rc file to activate (auto-detected from SHELL).
                       [possible values: zsh, bash, fish]
      --real <PATH>    Absolute path to the real Claude executable
                       (auto-detected from PATH).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent install-shim`

```text
Make plain agent commands (`claude`, `codex`, `opencode`, `pi`) launch inside
phux

Claude gets the same hook-fed shim as `install-claude`. Codex, `OpenCode` and pi
get a launch-only shim that declares the pane's agent identity; their state
comes from phux's screen-detection rules. One-shot runs (`codex exec`, `opencode
run`, `pi -p`, `--help`, piped I/O) go straight to the real binary. Every shim
lives in `~/.local/share/phux/shims`, activated by one shell rc block.

Usage: phux agent install-shim [FLAGS]

Flags:
      --agent <AGENT>  Only this agent (repeatable).
                       [possible values: claude, codex, opencode, pi]
      --all            Every agent installed on this machine; one not on `PATH`
                       is skipped.
      --shell <SHELL>  Shell rc file to activate (auto-detected from SHELL).
                       [possible values: zsh, bash, fish]
      --json           Print the per-agent result as JSON
                       (`phux.agent-shims/v1`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --json           Emit machine-readable JSON instead of the table.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent log`

```text
Read a pane's agent session stream

Attaches to the session as an observer, the way `phux rec` attaches to a pane:
the retained records arrive first and, with `--follow`, live records after them
until Ctrl-C or the session closes. There is no `--timeout`; run a following log
under a child-process deadline exactly as you would `phux watch`. A follower
that falls behind records the session has already evicted exits 1 rather than
skip them.

Usage: phux agent log [FLAGS] <TARGET>

Arguments:
  <TARGET>  The session: its resource id, the pane hosting it, or `%name`.

Flags:
      --follow         Keep streaming live records after the retained ones.
      --tail <N>       Return only the last N retained records.
      --json           Emit JSON: one envelope document, or under `--follow` one
                       record per line with no envelope (the `watch --json`
                       rule).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent native-command`

```text
Send a typed SDK intent to the exact `AgentSession` and activation

This never pastes, sends keys, takes another viewer's lease, or assumes that a
queued dialog response was consumed.

Usage: phux agent native-command <FLAGS> <TARGET>

Arguments:
  <TARGET>  `AgentSession` resource @N, not its parent Terminal.

Flags:
      --activation <ACTIVATION>   Exact native activation from the session's
                                  structured view.
      --operation-id <OPERATION_ID>  Nonzero command identity; retain it when
                                  querying an uncertain result.
      --intent <INTENT>           `NativeIntent` JSON: prompt, interrupt or
                                  answer with exact IDs.
      --json                      Emit the actual command receipt as JSON.
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket to dial (default:
                                  `$PHUX_SOCKET`)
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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --json
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent page copy`

```text
Print the host clipboard's text, read by a mirrored page's or screen's producer

Usage: phux agent page copy [--json] <TARGET>

Arguments:
  <TARGET>  The document's surface or tree.

Flags:
      --json
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --json
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent page key`

```text
Press one key in a mirrored page: Enter, Tab, Backspace, Escape, or an arrow

Usage: phux agent page key [--json] <TARGET> <KEY>

Arguments:
  <TARGET>  The page's surface or tree.
  <KEY>     The key, e.g. `Enter` or `ArrowDown`.

Flags:
      --json
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent page mirror`

```text
Mirror a browser page into a tree and a surface until Ctrl-C

Usage: phux agent page mirror [FLAGS] <PAGE>

Arguments:
  <PAGE>  A fragment of the page's title or URL, or `first`.

Flags:
      --port <PORT>       The browser's debugging port (default 9222).
      --pane <PANE>       The pane the documents bind to; this process's own
                          pane when absent.
      --interval <MS>     Milliseconds between accessibility-tree reads (default
                          1000).
      --parent-pid <PID>  Exit once this process is gone, as the app that
                          launched the mirror passes its own.
      --format <FORMAT>   Frame encoding: jpeg by default for a page mirror, png
                          for a window or display mirror. JPEG frames are
                          several times smaller; viewers older than JPEG support
                          (desktop before 0.57.0, Rune before 0.1.0-alpha.17)
                          show them as invalid.
                          [possible values: png, jpeg]
      --quality <Q>       JPEG quality, 1 to 100 (default 70).
      --max-width <PX>    Scale frames down to at most this many pixels wide.
      --json
  -h, --help              Print help

Global flags:
      --socket <PATH>     Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent page navigate`

```text
Load a URL in a mirrored page

Usage: phux agent page navigate [--json] <TARGET> <URL>

Arguments:
  <TARGET>  The page's surface or tree.
  <URL>     The URL to load.

Flags:
      --json
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --json
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --json
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent page type`

```text
Type text into a mirrored page's focused field

Usage: phux agent page type [--json] <TARGET> <TEXT>

Arguments:
  <TARGET>  The page's surface or tree.
  <TEXT>    The text to insert.

Flags:
      --json
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent prompt`

```text
Hand an agent a turn's worth of work, with a delivery receipt

The prompt text and Enter ride ONE acknowledged, idempotent operation, so a
caller that does not get an answer can ask again under the same operation id
without risking a duplicate turn — the failure fire-and-forget input cannot
avoid, because its only recovery is a resend. Enter is last, so a partial write
can only drop the submission and leave unsubmitted text, never submit a
truncated prompt.

The acknowledged path is required, not preferred: an older server or a satellite
target is refused rather than downgraded, because a success code that means "the
bytes are in the kernel queue" on one host and "accepted, maybe dropped" on
another is not branchable.

An OK is a kernel-queue receipt, not a consumption receipt. If delivery comes
back UNKNOWN, do not resend: read the pane.

With `--wait` the same process holds one connection across the submit, so every
state change it sees is strictly post-write, and the gate is satisfied only by
an observed TRANSITION — never by a level read of the current state, which a
crashed agent also reads as.

Acknowledged input is admitted one operation per pane: prompting different panes
in parallel is fine, but two concurrent prompts to the SAME pane collide, and
the later one is refused as busy.

Usage: phux agent prompt [FLAGS] <TARGET> <TEXT>

Arguments:
  <TARGET>  Target selector (resolves to one pane).
  <TEXT>    The prompt text. Single-line: a raw newline is refused, because a
            pane that has not enabled bracketed paste turns each one into a
            separate submission and no client can observe that mode.

Flags:
      --expect-agent <NAME>  Require the pane's declared agent name to be this
                             one.
      --expect-kind <KIND>   Require the pane's declared agent kind slug to be
                             this one.
      --wait                 After delivering, block until the agent transitions
                             into a lifecycle state.
      --until <STATE>        Lifecycle state to wait for; repeat to OR several.
                             Defaults to `idle`, `blocked`, `done`. Requires
                             `--wait`.
                             [possible values: idle, working, blocked, done]
      --timeout <SECS>       Give up waiting after this many seconds and exit
                             124. The prompt was still delivered. Requires
                             `--wait`.
      --json                 Emit the machine-readable result document instead
                             of staying quiet on success.
  -h, --help                 Print help

Global flags:
      --socket <PATH>        Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent question-receipt`

```text
Read a previously submitted response receipt without resending

Usage: phux agent question-receipt --question-json <QUESTION_JSON> --operation-id <OPERATION_ID>

Flags:
      --question-json <QUESTION_JSON>  Original exact question reference as
                                  JSON.
      --operation-id <OPERATION_ID>  Original nonzero decimal operation ID.
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket to dial (default:
                                  `$PHUX_SOCKET`)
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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent report-state`

```text
Report hook-sourced lifecycle evidence to the pane's detector

Usage: phux agent report-state <TARGET> <STATE>

Arguments:
  <TARGET>  Target selector (resolves to one pane).
  <STATE>   Lifecycle evidence from the integration hook.
            [possible values: working, blocked, done]

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --socket <PATH>             Server socket to dial (default:
                                  `$PHUX_SOCKET`)
```

## `phux agent send-keys`

```text
Send keys to a pane, but only if it still hosts the expected agent

The agent-addressed sibling of top-level `phux send-keys`, and it differs from
it in exactly one way: it re-checks the pane's declared agent identity
immediately before writing and refuses if the occupant changed. `phux send-keys`
addresses a pane and deliberately checks no identity; use that one when a pane
is what you mean.

Every key is validated before any byte is written, so a typo in the third key
cannot leave the first two delivered — and since the whole batch now rides ONE
acknowledged operation, that all-or-nothing promise covers delivery as well as
validation. A caller that loses the answer can ask again under the same
operation id instead of guessing whether the keys landed. For prose you want an
agent to act on, `phux agent prompt` is the verb.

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
      --json                 Emit machine-readable JSON instead of staying quiet
                             on success.
  -h, --help                 Print help

Global flags:
      --socket <PATH>        Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent session`

```text
Open or close a pane's agent session (an `AgentSession` resource)

An agent session is the server-side, producer-fed event log an agent harness
appends to with `phux agent emit` and anyone reads with `phux agent log`. It is
bound to the pane the agent runs in: closing the pane closes it, closing it
never touches the pane. Needs a server that advertises `RESOURCE_KINDS` (`phux
status --json`).

Usage: phux agent session <SUBCOMMAND>

Commands:
  close  Close a pane's agent session; the pane is untouched
  open   Open an agent session bound to a pane
  help   Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent session close`

```text
Close a pane's agent session; the pane is untouched

TARGET is the session (`@N`), the pane hosting it, or `%name`. Prints
`@N<TAB>closed`.

Usage: phux agent session close <TARGET>

Arguments:
  <TARGET>  The session: its resource id, the pane hosting it, or `%name`.

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent session open`

```text
Open an agent session bound to a pane

Spawns an `AgentSession` resource whose parent is the Terminal TARGET resolves
to: the server-side, producer-fed event log the agent's harness appends to with
`phux agent emit`, and the thing `%name`, `phux agent log`, and the sidebar
read. Closing the pane closes the session; closing the session never touches the
pane. Any local connection (this machine's socket or localhost) may append to
it, not only the one that opened it; a remote peer never may. The server does
not deduplicate: a pane that already has a live session gets a second one.

Refused with `unsupported_server` on a server that does not advertise
`RESOURCE_KINDS` (see `phux status --json`'s `features`).

Usage: phux agent session open <FLAGS> <TARGET>

Arguments:
  <TARGET>  The parent pane: a selector resolving to one Terminal (`@N`,
            `%name`, `session:group.pane`).

Flags:
      --provider <P>    Agent provider slug, e.g. `claude`.
      --native-id <ID>  The provider's own opaque session id, when it has one.
      --json            Emit the machine-readable result document instead of the
                        bare resource id.
  -h, --help            Print help

Global flags:
      --socket <PATH>   Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent set`

```text
Declare the agent identity and state associated with a pane

Writes the whole agent record (last writer wins), keeping the pane's kind when
`--kind` is omitted, then reads it back. Exits 1 (`agent_record_unconfirmed`)
when the read-back shows the write did not land or the server refused the read;
prints the confirmed record on success.

Usage: phux agent set <FLAGS> [TARGET]

Arguments:
  [TARGET]  Target selector (resolves to one pane). Omit for the focused pane.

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
      --json                   Print the confirmed `{schema_version, action,
                               terminal, record}` document; failures are one
                               JSON error line on stderr.
  -h, --help                   Print help

Global flags:
      --socket <PATH>          Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent show`

```text
Show inferred state for one pane

Usage: phux agent show [--json] [TARGET]

Arguments:
  [TARGET]  Target selector (resolves to one pane). Omit for the focused pane.

Flags:
      --json           Emit machine-readable JSON instead of the table.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent start`

```text
Start an agent INSIDE an existing shell pane, and return when it is ready for
input

The layout-free sibling of `phux launch`: it creates, splits, and moves nothing.
`launch` returns a Terminal id ("a pane now exists"); this returns a readiness
assertion about a pane that already existed, which is a different success
statement and therefore a different verb. The launch resolver is shared — the
same integration template, the same argv, the same provider-native session
identity — only the delivery differs: the pane's child is a live shell, so the
command is typed as one quoted line and submitted as one acknowledged
`APPLY_INPUT` batch.

Ready is the FIRST detector publication after submit, not `state == idle`. No
shipped detection manifest asserts `idle` positively — it is the fail-safe
fallthrough — so a gate built on it would report ready for a pane where nothing
launched. `--json` therefore reports the provenance of the answer (which rule
matched, or that none did) rather than an opaque word.

A `--kind` with no detection manifest is refused up front: without one the
readiness contract is unenforceable and the verb could only time out, after
having typed into the pane. `phux launch` and `phux spawn` keep working for any
agent whatsoever, because neither promises readiness.

Usage: phux agent start <FLAGS> <NAME> [ARGS]…

Arguments:
  <NAME>   Human-facing agent name to bind to the pane. Must match
           `^[a-z][a-z0-9_-]{0,31}$`.
  [ARGS]…  Extra arguments appended to the integration's launch command.

Flags:
      --kind <KIND>       Detection-manifest kind the started agent must
                          identify as (`claude`, `codex`, ...). `phux agent
                          explain --file` lists the loaded roster.
      --target <TARGET>   Existing pane to start into. Never created, split, or
                          moved.
      --integration <ID>  Launch integration id. Defaults to the unique enabled
                          integration whose `[agent_identity] kind` matches
                          `--kind` (so `--kind claude` resolves `claude-code`),
                          else the kind slug itself; two claimants are refused
                          by name.
      --timeout <SECS>    Give up waiting for readiness after this many seconds
                          and exit 124. The command was still typed.
      --no-wait           Submit and return without claiming readiness (exit 0,
                          `ready: false`).
      --force             Skip the available-shell precondition. Types the
                          launch command into the pane whatever is running
                          there.
      --json              Emit the machine-readable result document instead of a
                          line.
  -h, --help              Print help

Global flags:
      --socket <PATH>     Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent stats`

```text
Show each pane's agent work: tasks finished and time spent working

Prints the `phux.agent-stats/v1` document. `--publish` records the hook event in
the environment, then writes that Global key; the agent-stats plugin runs it
from its hooks.

Usage: phux agent stats [--publish]

Flags:
      --publish        Record the hook event and write the key.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent surface follow`

```text
Write every image as it arrives, each replacing the file

Usage: phux agent surface follow [FLAGS] <TARGET>

Arguments:
  <TARGET>  The surface.

Flags:
      --out <PATH>      Where each image goes; stdout when absent.
      --timeout <SECS>  Give up after this many seconds.
      --json
  -h, --help            Print help

Global flags:
      --socket <PATH>   Server socket to dial (default: `$PHUX_SOCKET`)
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
      --window-id <ID>    The CoreGraphics window id, instead of a name (macOS).
      --pane <PANE>       The pane the surface binds to; this process's own pane
                          when absent.
      --interval <MS>     Milliseconds between captures while no input arrives
                          (default 1000). After input it captures 50ms later,
                          then every 150ms for 2s.
      --parent-pid <PID>  Exit once this process is gone, as the app that
                          launched the mirror passes its own.
      --format <FORMAT>   Frame encoding: jpeg by default for a page mirror, png
                          for a window or display mirror. JPEG frames are
                          several times smaller; viewers older than JPEG support
                          (desktop before 0.57.0, Rune before 0.1.0-alpha.17)
                          show them as invalid.
                          [possible values: png, jpeg]
      --quality <Q>       JPEG quality, 1 to 100 (default 70).
      --max-width <PX>    Scale frames down to at most this many pixels wide.
      --dry-run-input     Log the input events viewers' intents would post
                          (macOS), or the Wayland requests and commands they
                          would send (Linux), instead; a refused capture
                          publishes a blank frame.
      --json
  -h, --help              Print help

Global flags:
      --socket <PATH>     Server socket to dial (default: `$PHUX_SOCKET`)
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
      --json
  -h, --help             Print help

Global flags:
      --socket <PATH>    Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent surface publish`

```text
Replace the surface's image from a PNG or JPEG file, or stdin

Usage: phux agent surface publish [--file <PATH>] [--json] <TARGET>

Arguments:
  <TARGET>  The surface.

Flags:
      --file <PATH>    The PNG or JPEG; stdin when absent.
      --json
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --json
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent surface standing`

```text
Run the configured `[[mirrors]]` entries, restarting any that exit

Runs each entry as this process's child, into its `mirror-<target>` session,
restarting any that exit. Rune runs this on macOS, where the server's own
children cannot hold Screen Recording access; one runs per server.

Usage: phux agent surface standing [--parent-pid <PID>]

Flags:
      --parent-pid <PID>  Exit once this process is gone, as the app that
                          launched it passes its own.
  -h, --help              Print help

Global flags:
      --socket <PATH>     Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent surface targets`

```text
List the displays and windows `mirror` can name on this host

Usage: phux agent surface targets [--json]

Flags:
      --json
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent tree click`

```text
Activate one element by node, not pixel: `--node ID` or `--name TEXT`

Usage: phux agent tree click [FLAGS] <TARGET>

Arguments:
  <TARGET>  The tree.

Flags:
      --node <ID>          The node's `id`, as the tree document gives it.
      --name <TEXT>        The node whose name (title or description) is TEXT,
                           ignoring case; an exact name beats a substring.
      --role <ROLE>        With `--name`, only nodes of this role (`AXButton`,
                           `push button`).
      --pixel              Click the node's centre on the window surface beside
                           the tree, skipping the producer's semantic action.
      --wait-until <TEXT>  After the click, wait until a tree document contains
                           this text.
      --timeout <SECS>     Give up waiting after this many seconds.
      --json
  -h, --help               Print help

Global flags:
      --socket <PATH>      Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent tree follow`

```text
Print every document as it arrives

Usage: phux agent tree follow [FLAGS] <TARGET>

Arguments:
  <TARGET>  The tree.

Flags:
      --until <TEXT>    Stop as soon as a document contains this text.
      --timeout <SECS>  Give up after this many seconds.
      --json
  -h, --help            Print help

Global flags:
      --socket <PATH>   Server socket to dial (default: `$PHUX_SOCKET`)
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
      --pid <PID>         The application's process id, instead of its name.
      --pane <PANE>       The pane the tree binds to; this process's own pane
                          when absent.
      --interval <MS>     Milliseconds between reads (default 500).
      --depth <N>         Deepest nesting to read (default 24).
      --parent-pid <PID>  Exit once this process is gone, as the app that
                          launched the mirror passes its own.
      --json
  -h, --help              Print help

Global flags:
      --socket <PATH>     Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent tree open`

```text
Open a tree under the pane its producer runs in

Usage: phux agent tree open --app <APP> [--json] <TARGET>

Arguments:
  <TARGET>  The parent pane.

Flags:
      --app <APP>      The application the tree mirrors.
      --json
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent tree publish`

```text
Replace the tree's document from a file, or stdin

Usage: phux agent tree publish [--file <PATH>] [--json] <TARGET>

Arguments:
  <TARGET>  The tree.

Flags:
      --file <PATH>    The document; stdin when absent.
      --json
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent tree snapshot`

```text
Print the tree's newest document, control characters shown as signs

Usage: phux agent tree snapshot [--json] <TARGET>

Arguments:
  <TARGET>  The tree.

Flags:
      --json
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent uninstall-claude`

```text
Remove the claude-in-phux shim and shell activation

Usage: phux agent uninstall-claude

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent uninstall-shim`

```text
Remove agent shims; the shell rc block goes with the last one

Usage: phux agent uninstall-shim [--agent <AGENT>] [--json]

Flags:
      --agent <AGENT>  Only this agent (repeatable). Default: all of them.
                       [possible values: claude, codex, opencode, pi]
      --json           Print the per-agent result as JSON
                       (`phux.agent-shims/v1`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent usage`

```text
Show the AI plan limits this host can see

Reads each signed-in subscription's limit windows from the vendor's own
credentials: Claude Code (its OAuth usage endpoint), Codex (the rate limits its
session ledgers record, or the live chatgpt.com usage endpoint when they are
old) and Grok Build (its credits allowance). Prints utilization and reset times
per plan. Credentials are only read, never refreshed, and go only to the vendor
that issued them; requests are spaced at least two minutes apart per vendor and
back off on rate limits, with the last reading reused in between.

`--publish` also writes the result to the server's `phux.usage/v1` Global
metadata key, which every client allowed `observe@global` can read and watch;
the usage plugin runs this from its hooks. A publish does nothing when another
is running or the last ran under ten seconds ago (unless `--refresh`), so bursts
of hooks stay cheap. A client may set `phux.usage.refresh/v1`; the next
hook-driven publish then skips the two-minute spacing. Does not start a server.

Usage: phux agent usage [FLAGS]

Flags:
      --json           Print the `phux.usage/v1` document instead of the human
                       view.
      --publish        Write the snapshot to the server's `phux.usage/v1` key.
      --refresh        Ask every vendor now instead of reusing a reading under
                       two minutes old (a rate-limit backoff still applies).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux agent wait`

```text
Block until a pane's agent TRANSITIONS into a lifecycle state

Satisfied only by an observed transition, never by a level read of the current
state. That distinction is the point of the verb: `idle` is normally the
detector's fail-safe fallthrough. Claude's OSC 9;4 remove signal can assert it
positively, but a level still cannot prove that the transition happened after
this wait's baseline. A gate that fired on a level would return success on a
corpse, instantly, and on any pane with no manifest at all.

The consequence is deliberate: a pane already resting in a target state when the
wait begins times out (124) rather than succeeding. `phux agent show` is the
level read; this verb reports transitions.

Subscribes before reading the baseline, so no transition is lost in between, and
re-reads on the `phux wait` cadence to recover an edge a dropped notification
never delivered. A record that goes away mid-wait ends it as a departure (exit
1), which is not a completion.

Usage: phux agent wait [FLAGS] [TARGET]

Arguments:
  [TARGET]  Target selector (resolves to one pane). Omit for the focused pane.

Flags:
      --any             Wait for the first matching transition from any local
                        agent in the fleet instead of resolving one pane.
      --until <STATE>   Lifecycle state to wait for; repeat to OR several.
                        Defaults to `idle`, `blocked`, `done` — the three ways a
                        turn ends. `unknown` is not spellable: it is departure,
                        not a state.
                        [possible values: idle, working, blocked, done]
      --timeout <SECS>  Give up after this many seconds and exit 124. Unbounded
                        when omitted, matching `phux wait` — always pass one in
                        a script.
      --json            Emit the machine-readable result document instead of a
                        line.
  -h, --help            Print help

Global flags:
      --socket <PATH>   Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux api`

```text
Discover and call this server's public operations

Results are JSON. Select a registered server with `--remote`, or use the local
socket. This does not start a server or enroll a new host. Discovery can display
operations this CLI does not yet know how to call.

Usage: phux api [--remote <HOST>] <SUBCOMMAND>

Commands:
  call      Call a typed public operation without resolving names or changing
            focus
  describe  Read the full input, output, authorization, and recovery contract
            for one operation
  list      List the connected server's public operations and their contracts
  help      Print this message or the help of the given subcommand(s)

Flags:
      --remote <HOST>  Registered phux host to connect to instead of the local
                       server.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --socket <PATH>        Server socket to dial (default: `$PHUX_SOCKET`)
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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux api list`

```text
List the connected server's public operations and their contracts

Usage: phux api list

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux approvals`

```text
List actions held for approval

A workload whose grant holds `?signal`, `?terminate`, or `?input` on a page,
window, or display class has those actions (kills and signals, session and pane
ends, document input) held by the server until someone holding the same verbs
un-held on the same subject approves or denies them. This lists what is waiting:
the id, who asked, the held method, its subjects, and the time left before it
expires.

Usage: phux approvals [--json]

Flags:
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux approve`

```text
Approve a held action

Releases the held action ID once: the server runs it as the workload that asked,
under that workload's own grant, and answers that workload. Asks on a terminal;
pass `--yes` when stdin is not one. Credential requests require interactive
review of the exact references and identities; `--yes` cannot approve them.

Usage: phux approve [--yes] [--json] <ID>

Arguments:
  <ID>  The approval id `phux approvals` lists.

Flags:
      --yes            Approve a noncredential held action without asking.
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux archive export`

```text
Write the running server's sessions as a JSON archive

Usage: phux archive export [-o --output <PATH>] [--projection <PREFIX>]

Flags:
  -o, --output <PATH>        Write the archive to a path instead of stdout.
      --projection <PREFIX>  Read each session's split tree from this projection
                             key PREFIX (`<PREFIX>.layout/v1`) instead of the
                             shared default, appending `/<session-id>` itself
                             for each session archived. Unlike every other
                             `--projection` flag, this one takes a bare prefix,
                             not a full key: a full `<prefix>.layout/v1/<id>`
                             key is refused. A session with nothing stored under
                             its own key falls back to its bare pane list; when
                             this flag is given, that absence is also reported
                             on stderr.
  -h, --help                 Print help

Global flags:
      --socket <PATH>        Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux archive import`

```text
Recreate an archive's missing sessions without starting them

Each missing session becomes a persistent session with its archived host,
project, project link, and directory, and each archived local pane a dormant
record in its arrangement; nothing is launched until `phux restore`. A session
of the same name already on the server is skipped.

Usage: phux archive import [--plan] <ARCHIVE>

Arguments:
  <ARCHIVE>  JSON archive path, or '-' to read from stdin.

Flags:
      --plan           Print the archive's session, host, and directory
                       organization and do not dial a server.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux ask`

```text
Report that an agent in a pane is waiting on a human answer.

This is the opt-in hook contract for configured integrations: it emits the same
`asked` event as the `phux-ask` title sentinel without writing escape sequences
into the target terminal. TARGET is resolved client-side and the command neither
attaches nor resizes the pane.

Examples:
phux ask work:1.0 --id deploy --suggest Yes --suggest No "Deploy?"
phux ask @3 --json "Need approval"

Usage: phux ask [FLAGS] <TARGET> <QUESTION>

Arguments:
  <TARGET>    Target selector: session, session:group, session:group.pane, @id,
              or `.` (focused). `=` is unsupported by headless commands.
  <QUESTION>  Human-facing question text.

Flags:
      --id <ID>                 Stable question id for answer correlation.
                                (default: )
      --suggest <TEXT>          Suggested answer. Repeat to preserve display
                                order.
      --elapsed-seconds <SECS>  Seconds the agent has already been waiting.
      --json                    Emit stable, versioned JSON on stdout instead of
                                the human view. On failure, stdout stays empty
                                and stderr carries one JSON error object.
  -h, --help                    Print help

Global flags:
      --socket <PATH>           Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux attach`

```text
Attach to a session, here or on a registered host

Interactive: requires a TTY. With no name, attaches to the most-recently-focused
session, auto-spawning a server if none is running.

Attach never creates a session on a running server: an unknown name is an error
(`phux new NAME` creates one). With no server running, the auto-spawned server
seeds its first session under NAME.

A name registered as a host (`phux host add`) shadows a local session of the
same name: `phux attach NAME` dials the registered host instead of the local
socket. Pass `--socket` to force the local reading of the name.

Usage: phux attach [FLAGS] [SESSION]

Arguments:
  [SESSION]  Session name (matches the name used at creation time).

             Omit to attach to the most-recently-focused session.

Flags:
  -h, --help                      Print help

Direct dial:
      --quic <HOST:PORT>          Attach over QUIC to a remote `phux server
                                  --quic` listener at this `HOST:PORT` instead
                                  of the local Unix socket. HOST may be an IP
                                  literal or a DNS name (e.g. a Tailscale
                                  `MagicDNS` name), resolved before dialing.
                                  QUIC is always TLS 1.3-encrypted. A target
                                  resolving to loopback trusts the server's
                                  self-signed cert for local dev; any routable
                                  address requires `--cert-fingerprint` (the
                                  value `phux pair` prints on the server host).
      --ws <URL>                  Attach over WebSocket to a `phux server
                                  --listen` endpoint. Use `ws://HOST:PORT` for
                                  loopback dev, or `wss://HOST:PORT` with
                                  `--token` and `--cert-fingerprint` for
                                  routable remote attach. This is the TCP
                                  fallback when UDP/QUIC is blocked.
      --token <TOKEN>             Bearer pairing token (hex) for an
                                  authenticated QUIC listener, as minted by
                                  `phux pair`. QUIC sends it as the stream's
                                  opening preamble; WebSocket sends it as
                                  `Authorization: Bearer`. Requires `--quic` or
                                  `--ws`.
      --cert-fingerprint <FP>     Pin the QUIC server's certificate by its
                                  SHA-256 fingerprint (the value `phux pair`
                                  prints). Required to dial any non-loopback
                                  `--quic`/`--ws wss://` address. Requires
                                  `--quic` or `--ws`.
      --tls-server-name <NAME>    TLS server name (SNI) to offer the remote
                                  listener. With `--quic` it names a relay
                                  route: `--quic` is the relay,
                                  `--cert-fingerprint` its pin, and
                                  `--ca-fingerprint` is required. WebSocket
                                  defaults to the URL host. Requires `--quic` or
                                  `--ws`.
      --ca-fingerprint <SHA256>   The certificate authority of the server behind
                                  a relay route (`sha256:` and 64 hex digits,
                                  the `ca_fingerprint` `phux pair --relay-route`
                                  prints). The session runs end to end with that
                                  server inside the relayed stream, so the relay
                                  sees only ciphertext. Requires `--quic` and
                                  `--tls-server-name`.

Remote host:
      --remote <[USER@]HOST[:PORT]>  Attach to a phux server on another machine,
                                  ssh-style: `--remote me@mini`. Resolves to
                                  a registered host when there is one,
                                  otherwise pairs the host first (over a
                                  `--code`, or over your existing ssh trust)
                                  and registers the result, so every later
                                  attach is a direct QUIC dial with no ssh in
                                  the path.

                                  PORT defaults to 8788, the port a server
                                  auto-binds on its overlay address. The `user@`
                                  half names the ssh destination used to pair;
                                  it is not sent on the wire.
      --code <LINK>               Pair `--remote` from a
                                  `https://phux.sh/connect?...` link (or its
                                  `phux://connect?...` spelling) instead of over
                                  ssh — the same link `phux pair` prints and
                                  `phux pair --qr` renders. Quote it: it
                                  contains `&`.
      --no-enroll                 Never shell out to ssh for `--remote`. An
                                  unregistered host is refused with its remedies
                                  named instead of paired.
      --ssh <[USER@]HOST>         Attach mosh-style over ssh: run `phux
                                  bootstrap` on the host through ssh, which
                                  starts the server there if needed and opens a
                                  QUIC listener for this attach alone, then dial
                                  it directly. ssh authenticates you (password
                                  and 2FA prompts work) and exits once the
                                  session is up; the session itself rides QUIC,
                                  so it roams and renders locally. Needs no
                                  service or overlay network on the host. The
                                  host opens that listener only under `[policy]
                                  mode = "paired"`, and admits only an enrolled
                                  client certificate (`PHUX_WORKLOAD_CERT`).
                                  Without both, or when UDP cannot reach it, the
                                  local client attaches through ssh itself. The
                                  host is anything ssh accepts, including
                                  `ssh://user@host:port` and aliases from
                                  `~/.ssh/config`.
      --remote-phux <PATH>        The `phux` to run on the `--ssh` host, for
                                  when a non-interactive ssh shell's `PATH` does
                                  not find it (a Homebrew or Nix install).
                                  (default: phux)
      --udp-ports <MIN-MAX>       Bind the `--ssh` host's listener to a UDP port
                                  in this inclusive range, e.g. `60000-61000`,
                                  so one firewall rule covers every attach. Any
                                  free port by default.

Attach role:
      --viewer                    Attach as a viewer: watch every pane, type
                                  into none. The server refuses this attach's
                                  input, and widening it takes a fresh attach
                                  without the flag, which every watcher sees.
                                  Your viewport still sizes the panes.
      --take                      Attach and take the wheel: seize the input
                                  lease of every pane this attach opens, in the
                                  same step as the attach. The previous holder
                                  stays attached. The `give-input` key or a
                                  detach hands it back.
      --lock-size                 Lock this client's view size: while it is
                                  attached, other clients see its panes
                                  letterboxed or cropped instead of resizing
                                  them. `defaults.lock-size = true` makes it the
                                  default; the palette's "Unlock view size"
                                  releases it.

Recording:
      --rec <PATH>                Record this session (.cast, .gif, or .apng)
      --rec-format <FMT>          Recording format, overriding PATH's extension
                                  [possible values: cast, gif, apng]

Global flags:
      --socket <PATH>             Server socket to dial (default:
                                  `$PHUX_SOCKET`)
```

## `phux audit`

```text
Read and verify this host's signed audit log

The server appends one signed, hash-chained `phux.audit/v1` record per
connection, authorization decision, approval, credential change, file transfer
and input lease to `audit/audit.jsonl` in the state directory. `tail` prints the
newest records (`-f` follows); `verify` checks the chain and every signature and
names the first bad record. Both read the files directly, so they work with no
server running.

Usage: phux audit <SUBCOMMAND>

Commands:
  tail    Print the newest records, oldest first
  verify  Check the hash chain and every signature; exits 1 at the first bad
          record and names its seq
  help    Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux audit tail`

```text
Print the newest records, oldest first

Usage: phux audit tail [FLAGS]

Flags:
  -n, --lines <NUM>      How many records to print; 20 when omitted.
  -f, --follow           Keep printing records as the server appends them.
      --since-seq <SEQ>  Only records with this seq or later.
      --json             Print each record as its stored JSON line instead of a
                         summary.
  -h, --help             Print help

Global flags:
      --socket <PATH>    Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux audit verify`

```text
Check the hash chain and every signature; exits 1 at the first bad record and
names its seq

Usage: phux audit verify [--json]

Flags:
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux channel`

```text
Show or switch the release channel.

Bare `phux channel` reports the rail this install follows and what is published
there. `phux channel next` follows green `main`; `phux channel latest` (also
`stable`) follows the numbered GitHub releases. Switching persists the choice
and runs the same update path as `phux update --channel`, so live panes survive.

Examples:
phux channel
phux channel next
phux channel latest

Usage: phux channel [--json] [CHANNEL]

Arguments:
  [CHANNEL]  Channel to follow. Omit to report the current rail without changing
             it.
             [possible values: stable, next, lts]

Flags:
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux chat invite`

```text
Create a single-use messaging invite and store a welcome message

Usage: phux chat invite [FLAGS] <NAME>

Arguments:
  <NAME>  A new local name for this conversation.

Flags:
      --hub <HOST:PORT>       Address the friend can reach. Defaults to the live
                              QUIC listener.
  -m, --message <MESSAGE>     The first real message the joining peer receives.
                              (default: Hello! Welcome to our phux
                              conversation.)
      --expires-in <MINUTES>  Minutes the invitation remains redeemable.
                              (default: 10)
      --json                  Emit stable, versioned JSON on stdout instead of
                              the human view. On failure, stdout stays empty and
                              stderr carries one JSON error object.
  -h, --help                  Print help

Global flags:
      --socket <PATH>         Server socket to dial (default: `$PHUX_SOCKET`)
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
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --json                  Emit stable, versioned JSON on stdout instead of
                              the human view. On failure, stdout stays empty and
                              stderr carries one JSON error object.
  -h, --help                  Print help

Global flags:
      --socket <PATH>         Server socket to dial (default: `$PHUX_SOCKET`)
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
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux claim`

```text
Claim paths so other agents leave them alone

A claim covers its path and everything under it, lives in the work store, and
lapses at its deadline. Every atomic acquisition receives one fence. Taking
again never adopts a live lease, even from the same pane; `renew FENCE` and
`release FENCE` require its exact receipt. Exclusive acquisitions conflict on
overlapping paths; shared holders can coexist. Process exit does not free a
lease. Claims are advisory: they tell agents who is working where, and nothing
stops a write.

`--json` prints a document whose `schema` is `phux.coord/v1`. Exit status: 0
success; 1 a live acquisition conflicts, and nothing was claimed, or the store
failed; 2 the command line was refused.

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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux claim list`

```text
List live claims

Usage: phux claim list [FLAGS]

Flags:
      --path <PATH>       Only claims covering this path or under it.
      --holder <ADDRESS>  Only this holder's.
      --json              Emit stable, versioned JSON on stdout instead of the
                          human view. On failure, stdout stays empty and stderr
                          carries one JSON error object.
  -h, --help              Print help

Global flags:
      --socket <PATH>     Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux claim release`

```text
Release precisely one acquisition; repeating stale cleanup is harmless

Usage: phux claim release [--as <ADDRESS>] [--json] <FENCE>

Arguments:
  <FENCE>  The fence returned when this acquisition was granted.

Flags:
      --as <ADDRESS>   Speak as this address instead of this pane.
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux claim renew`

```text
Renew a live acquisition without changing its paths or sharing mode

Usage: phux claim renew [FLAGS] <FENCE>

Arguments:
  <FENCE>  The fence returned when this acquisition was granted.

Flags:
      --ttl <SECS>     New lifetime from now. Default 3600, at most 86400
                       seconds.
      --as <ADDRESS>   Speak as this address instead of this pane.
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux claim take`

```text
Claim paths, all or none; exits 1 naming the holders on a conflict

Usage: phux claim take [FLAGS] <PATH>…

Arguments:
  <PATH>…  Paths to claim. Each covers everything under it.

Flags:
      --shared         Share with shared acquisitions; taking never renews a
                       live lease.
      --ttl <SECS>     Seconds until the claim lapses unless renewed. Default
                       3600, at most 86400.
      --note <TEXT>    Why, shown to anyone the claim blocks.
      --as <ADDRESS>   Speak as this address instead of this pane.
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux completion`

```text
Print a shell completion script on stdout.

The script is generated from the binary's own argument parser, so it always
matches the verbs this build actually accepts. It contacts no server and reads
no config, which is what makes it safe to run from a shell startup file.

Regenerate after upgrading phux; a stale script completes verbs the installed
binary no longer has.

Install it the way your shell prefers. Examples:
phux completion zsh > ~/.zfunc/_phux (~/.zfunc must be on $fpath)
phux completion bash > ~/.local/share/bash-completion/completions/phux
phux completion fish > ~/.config/fish/completions/phux.fish

Usage: phux completion <SHELL>

Arguments:
  <SHELL>  Shell dialect to generate for.
           [possible values: bash, elvish, zsh, fish, nu, powershell]

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux config`

```text
Inspect, scaffold, and reload the config file

phux is config-driven: defaults ship in the binary and your `config.toml` is a
sparse overlay merged on top. These subcommands never touch a running server,
except `reload`, which signals attached clients to re-read their config in
place.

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
  reload             Re-read the layered config and apply it to running clients
                     in place
  run                Execute one locally configured plugin action on this
                     machine
  shell-integration  Print the snippet that makes a shell mark prompts and
                     commands
  show               Print the effective config (shipped defaults + your
                     overrides) as TOML
  help               Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux config agents`

```text
List configured agents, merged with live pane state when a server is running

Usage: phux config agents [--json]

Flags:
      --json           Emit a stable JSON document instead of human text.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --json           Emit a stable JSON document instead of human text.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux config distro current`

```text
Show the selected managed distro, not arbitrary user extends layers

Usage: phux config distro current [--json]

Flags:
      --json           Emit a stable JSON document.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux config distro list`

```text
List bundled names in search precedence, sorted by name

Usage: phux config distro list [--json]

Flags:
      --json           Emit a stable JSON document.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux config distro off`

```text
Remove only the managed distro entry, leaving personal config intact

Usage: phux config distro off [--json]

Flags:
      --json           Emit a stable JSON document.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux config distro use`

```text
Validate and select a bundled name or a layer file/directory path

Preserves comments, user overrides, and other extends entries.

Usage: phux config distro use [--json] <NAME_OR_PATH>

Arguments:
  <NAME_OR_PATH>

Flags:
      --json           Emit a stable JSON document.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --json                Emit TOML, the fidelity report, and saved paths in
                            one JSON document.
  -h, --help                Print help

Global flags:
      --socket <PATH>       Server socket to dial (default: `$PHUX_SOCKET`)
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

Usage: phux config init [--force] [--distro <NAME_OR_PATH>]

Flags:
      --force                  Overwrite an existing config file instead of
                               refusing.
      --distro <NAME_OR_PATH>  Starter distribution to extend: a bundled name
                               (resolved under `$PHUX_DISTROS_DIR`, the XDG data
                               dir, or the repo checkout) or a path to a distro
                               layer `.toml` / directory.
  -h, --help                   Print help

Global flags:
      --socket <PATH>          Server socket to dial (default: `$PHUX_SOCKET`)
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
  [ACTION]  Only show bindings for this action, such as `split-pane`.

Flags:
      --json           Emit a stable JSON document instead of human text.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux config labs`

```text
List, turn on, or turn off labs: the feature flags all of phux reads

A lab is a feature that is off (or decided for you) until it is ready. Choices
live under `[labs]` in config.toml, which the server, the terminal UI and Rune
all read, so one choice reaches every part that acts on the lab (its scope).
Every client lists Labs. `developer` turns developer mode, observability for
working on phux, on or off.

Examples:
phux config labs list
phux config labs set predictive-echo on
phux config labs developer on

Usage: phux config labs <SUBCOMMAND>

Commands:
  developer  Turn developer mode on or off: observability such as Rune's
             performance overlay
  list       Every lab with its state and scope, and whether developer mode is
             on
  set        Turn a lab on or off, or back to its default
  help       Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux config labs developer`

```text
Turn developer mode on or off: observability such as Rune's performance overlay

Usage: phux config labs developer [--json] <STATE>

Arguments:
  <STATE>  on or off.
           [possible values: on, off]

Flags:
      --json           Emit a stable JSON document.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux config labs list`

```text
Every lab with its state and scope, and whether developer mode is on

Usage: phux config labs list [--json]

Flags:
      --json           Emit a stable JSON document.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --json           Emit a stable JSON document.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux config path`

```text
Print the resolved config path

Pure path math: prints the path whether or not the file exists.

Usage: phux config path

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux config plugins`

```text
List plugin manifests declared by `[[plugins]]`

Usage: phux config plugins [--json]

Flags:
      --json           Emit a stable JSON document instead of human text.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux config reload`

```text
Re-read the layered config and apply it to running clients in place

Validates the config locally first (a broken file fails here, with the parse
error, and nothing is signalled), then rings the `phux.config.reload/v1`
doorbell on the server so every attached client re-reads its own config file and
rebuilds keybindings, theme, and status bar without restarting. Clients whose
re-read fails keep their previous config. Deliberately explicit — the config
file is never watched.

Usage: phux config reload

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux config run`

```text
Execute one locally configured plugin action on this machine

Usage: phux config run [FLAGS] <PLUGIN> <ACTION>

Arguments:
  <PLUGIN>  Configured plugin id.
  <ACTION>  Plugin-local action id.

Flags:
      --timeout <SECS>      Give up after this many seconds. Omit to wait
                            indefinitely.
      --cwd <PATH>          Override the action cwd. Relative paths resolve
                            under plugin root.
      --target-json <JSON>  Explicit target facts as a JSON object; never
                            selects or dials a server.
      --input-json <JSON>   Application-specific action input as JSON.
      --json                Emit the structured action result as JSON.
  -h, --help                Print help

Global flags:
      --socket <PATH>       Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux config shell-integration`

```text
Print the snippet that makes a shell mark prompts and commands

phux reads the prompt and command marks a shell emits (OSC 133): `phux wait
--output-only`, copy mode's "last command's output" key and the exit-code widget
rely on them. This prints the snippet for zsh, bash or fish; it contacts no
server and reads no config.

Examples:
eval "$(phux config shell-integration zsh)" (in ~/.zshrc)
eval "$(phux config shell-integration bash)" (in ~/.bashrc)
phux config shell-integration fish | source (in config.fish)

Usage: phux config shell-integration <SHELL>

Arguments:
  <SHELL>  The shell to print the snippet for: zsh, bash or fish.
           [possible values: bash, elvish, zsh, fish, nu, powershell]

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux config show`

```text
Print the effective config (shipped defaults + your overrides) as TOML

With `--default`, print the shipped defaults verbatim instead, ignoring any user
config. With `--layers`, print which layer of the `extends` stack set each
effective key instead of the values.

Usage: phux config show [FLAGS]

Flags:
      --default        Show the shipped defaults verbatim, not the merged
                       result.
      --layers         Attribute each effective key to the layer that set it
                       (embedded defaults / `extends` layers / your config
                       file).
      --json           With --layers: emit a stable JSON document instead of
                       human text.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux cp`

```text
Copy one file from one host on the hub to another.

SRC is an absolute path on the server you connect to (`/etc/hostname`) or
`HOST:/absolute/path` on a satellite. DEST is `HOST:` and has no path. The file
lands in that host's upload sandbox: the server chooses the directory and the
name, and the command prints the path.

A live terminal on the destination host selects the host. `--pane` names one.
With no live terminal the command fails with `no live terminal on HOST; open one
or pass --pane`.

The copy runs on this client. It reads with GET_FILE and writes with PUT_FILE,
one chunk at a time, and resumes from the last acknowledged offset if the
connection drops. The file is published only when the source SHA-256 matches the
digest the destination verified. A file over the 67108864 byte limit is refused
before anything is written.

cp dials configured remote transports headlessly; it never pairs over SSH.
`--json` prints `src`, `dst_host`, `dst_path`, `bytes`, and `sha256`.

Usage: phux cp [FLAGS] <SRC> <DST>

Arguments:
  <SRC>  Absolute path on the server, or `HOST:/absolute/path` on a satellite.
  <DST>  Destination host, written `HOST:` with no path.

Flags:
      --pane <TARGET>             Terminal on the destination host. Without it,
                                  any live terminal there.
      --timeout <SECS>            Overall deadline in seconds, bounded to
                                  1..=3600.
                                  (default: 60)
      --json                      Print `src`, `dst_host`, `dst_path`, `bytes`,
                                  and `sha256` on stdout.
      --remote <[USER@]HOST[:PORT]>  Run against the phux server on another
                                  machine instead of the local socket,
                                  ssh-style: `--remote me@mini`. Same target
                                  and resolution as `phux attach --remote`: a
                                  registered host is dialed directly over
                                  QUIC or WSS, and an unregistered one is
                                  paired over your ssh trust first and
                                  remembered (except `ls`, `version`,
                                  `whoami`, `doctor`, `upload`, `download`,
                                  and calls with `--json`: these never pair
                                  and refuse unregistered hosts, naming
                                  remedies). PORT defaults to 8788. Cannot
                                  combine with `--socket`.
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket to dial (default:
                                  `$PHUX_SOCKET`)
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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --remote <[USER@]HOST[:PORT]>  Run against the phux server on another
                                  machine instead of the local socket,
                                  ssh-style: `--remote me@mini`. Same target
                                  and resolution as `phux attach --remote`: a
                                  registered host is dialed directly over
                                  QUIC or WSS, and an unregistered one is
                                  paired over your ssh trust first and
                                  remembered (except `ls`, `version`,
                                  `whoami`, `doctor`, `upload`, `download`,
                                  and calls with `--json`: these never pair
                                  and refuse unregistered hosts, naming
                                  remedies). PORT defaults to 8788. Cannot
                                  combine with `--socket`.
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket to dial (default:
                                  `$PHUX_SOCKET`)
```

## `phux credentials serve`

```text
Serve approved requests using the local 1Password desktop integration

Usage: phux credentials serve <FLAGS>

Flags:
      --name <NAME>               Provider name requesters select.
      --account <ACCOUNT>         1Password account selector (not a secret).
      --remote <[USER@]HOST[:PORT]>  Run against the phux server on another
                                  machine instead of the local socket,
                                  ssh-style: `--remote me@mini`. Same target
                                  and resolution as `phux attach --remote`: a
                                  registered host is dialed directly over
                                  QUIC or WSS, and an unregistered one is
                                  paired over your ssh trust first and
                                  remembered (except `ls`, `version`,
                                  `whoami`, `doctor`, `upload`, `download`,
                                  and calls with `--json`: these never pair
                                  and refuse unregistered hosts, naming
                                  remedies). PORT defaults to 8788. Cannot
                                  combine with `--socket`.
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket to dial (default:
                                  `$PHUX_SOCKET`)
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
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux detach`

```text
Detach clients from a session

The CLI counterpart to the `C-a d` keybinding. With `SESSION`, detaches every
client attached to that session; with no argument, detaches every attached
client on the server. Each target client's TUI exits cleanly. Useful for
scripting or reclaiming a session that's attached (or wedged) elsewhere.

Usage: phux detach [FLAGS] [SESSION]

Arguments:
  [SESSION]  Session to detach clients from. Omit to detach every attached
             client on the server.

Flags:
      --yes                       Detach without asking.

                                  Without it, `phux detach` asks on a terminal,
                                  and when stdin is not one it refuses with exit
                                  2 having sent nothing.
      --json                      Emit stable, versioned JSON on stdout instead
                                  of the human view. On failure, stdout stays
                                  empty and stderr carries one JSON error
                                  object.
      --remote <[USER@]HOST[:PORT]>  Run against the phux server on another
                                  machine instead of the local socket,
                                  ssh-style: `--remote me@mini`. Same target
                                  and resolution as `phux attach --remote`: a
                                  registered host is dialed directly over
                                  QUIC or WSS, and an unregistered one is
                                  paired over your ssh trust first and
                                  remembered (except `ls`, `version`,
                                  `whoami`, `doctor`, `upload`, `download`,
                                  and calls with `--json`: these never pair
                                  and refuse unregistered hosts, naming
                                  remedies). PORT defaults to 8788. Cannot
                                  combine with `--socket`.
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket to dial (default:
                                  `$PHUX_SOCKET`)
```

## `phux doctor`

```text
Diagnose the install: config, socket, server

Composes the checks that already exist as separate verbs and reports one
verdict, because knowing which four commands to run and how to read each one is
exactly what someone debugging phux does not have.

Read-only. Exits 1 if any check failed; warnings alone exit 0, since a stopped
server is a normal state and not a broken install.

After the checks comes "What works here": agent status, notifications, remote
reach, file transfer, restore after restart and the agent skill, each with the
reason and the fix. A capability that is off is not a failure. One line counting
warnings and failures closes the report. `--json` carries the list as
`checklist`. `--remote HOST` asks that machine's server for its list instead.

Usage: phux doctor [--json] [--remote <[USER@]HOST[:PORT]>]

Flags:
      --json                      Emit a stable JSON document instead of human
                                  text.
      --remote <[USER@]HOST[:PORT]>  Run against the phux server on another
                                  machine instead of the local socket,
                                  ssh-style: `--remote me@mini`. Same target
                                  and resolution as `phux attach --remote`: a
                                  registered host is dialed directly over
                                  QUIC or WSS, and an unregistered one is
                                  paired over your ssh trust first and
                                  remembered (except `ls`, `version`,
                                  `whoami`, `doctor`, `upload`, `download`,
                                  and calls with `--json`: these never pair
                                  and refuse unregistered hosts, naming
                                  remedies). PORT defaults to 8788. Cannot
                                  combine with `--socket`.
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket to dial (default:
                                  `$PHUX_SOCKET`)
```

## `phux download`

```text
Download a file from the server you connect to, or from one of its satellites,
to this client's filesystem.

SOURCE is an absolute path on that server (`/Users/me/deck.pptx`) or
`HOST:/path` for a satellite the server federates; any regular file the serving
user can read. LOCAL defaults to SOURCE's file name in the current directory,
and a directory LOCAL receives the file under its name. An existing LOCAL is
refused unless --force replaces it. Bytes land in a fresh sibling `.phux-part`
file and move into place only after the whole-file SHA-256 verifies, so a
refusal leaves nothing behind.

Download dials configured remote transports headlessly; it never pairs over SSH.
The timeout covers resolution and transfer. Completed prints LOCAL; --json
prints the receipt for completed or refused outcomes. Refused exits nonzero.

Usage: phux download [FLAGS] <SOURCE> [LOCAL]

Arguments:
  <SOURCE>  Absolute path on the server, or `HOST:/path` on a satellite.
  [LOCAL]   Destination file or directory on this client's filesystem.

Flags:
      --force                     Replace an existing LOCAL.
      --timeout <SECS>            Overall deadline in seconds, bounded to
                                  1..=3600.
                                  (default: 60)
      --json                      Print the structured receipt on stdout,
                                  including refusals.
      --remote <[USER@]HOST[:PORT]>  Run against the phux server on another
                                  machine instead of the local socket,
                                  ssh-style: `--remote me@mini`. Same target
                                  and resolution as `phux attach --remote`: a
                                  registered host is dialed directly over
                                  QUIC or WSS, and an unregistered one is
                                  paired over your ssh trust first and
                                  remembered (except `ls`, `version`,
                                  `whoami`, `doctor`, `upload`, `download`,
                                  and calls with `--json`: these never pair
                                  and refuse unregistered hosts, naming
                                  remedies). PORT defaults to 8788. Cannot
                                  combine with `--socket`.
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket to dial (default:
                                  `$PHUX_SOCKET`)
```

## `phux forward`

```text
Listen on this machine and carry each TCP connection to a port on the machine
the phux server runs on, like `ssh -L`, through the phux connection you already
have.

`-L 3000:localhost:8080` listens on 127.0.0.1:3000 here and reaches
localhost:8080 there; a leading BIND_ADDR changes the local address, and `-L
5173` alone is `-L 5173:localhost:5173`. The server dials only its own loopback
(`localhost`, `127.0.0.1`, `::1`, and names under `localhost`) unless its
`[forward] allow` lists the target. If the phux connection drops, open
connections are closed, the listener stays, and new connections are served once
it reconnects.

`@3` forwards the ports pane @3 listens on when the run starts, each on the same
port here when it is free; `@3:5173` only that one.

A target that is an absolute path is a Unix socket: `-L 8080:/run/app.sock`
reaches a socket on the server that its `[forward] allow` lists exactly, and `-R
8080:/tmp/dev.sock` one on this machine.

`-R 8080:localhost:3000` is the reverse, like `ssh -R`: the server listens on
its own 127.0.0.1:8080 and each connection there reaches localhost:3000 on this
machine. A leading `localhost:` (both loopback families), `127.0.0.1:` or
`[::1]:` picks the server's address; it never listens beyond loopback. Port 0
lets the server pick, and the line printed names the port. After a reconnect it
listens on the same port again.

`-L`, `@N` and `-R` combine in one run, which lasts until Ctrl-C or until none
is left; a `-R` port another program took while the connection was down is
dropped with a warning and the rest go on. `phux forward ls` lists every forward
listener on the server, from every client, and `phux forward close ID` stops
one: a server listener stops accepting and its open connections go on; a
listener here stops listening.

`--agent` serves this machine's ssh-agent to the panes on that server instead,
like `ssh -A`, when the server has `[forward] agent = true`: `ssh` and `git` in
a pane there can list your keys and ask for signatures, and every signature is
shown here for a yes or no first. Nothing can add or remove keys. Runs in the
foreground until Ctrl-C.

Usage: phux forward [FLAGS] [PANE] [SUBCOMMAND]

Commands:
  close  Stop a forward listener, whichever client holds it
  ls     List every forward listener on the server, from every client
  help   Print this message or the help of the given subcommand(s)

Arguments:
  [PANE]  A pane whose listening ports to forward: `@N`, or `@N:PORT` for one.

Flags:
  -L <SPEC>                       What to forward:
                                  `[BIND_ADDR:]LOCAL_PORT:REMOTE_HOST:REMOTE_PORT`,
                                  `[BIND_ADDR:]LOCAL_PORT:/SOCKET` for a Unix
                                  socket there, or `PORT` for
                                  `PORT:localhost:PORT`. Repeat for more than
                                  one.
  -R <SPEC>                       What to forward back:
                                  `[BIND_ADDR:]SERVER_PORT:LOCAL_HOST:LOCAL_PORT`,
                                  `[BIND_ADDR:]SERVER_PORT:/SOCKET` for a Unix
                                  socket here, or `PORT` for
                                  `PORT:localhost:PORT`, listening on the
                                  server's loopback. Repeat for more than one.
      --agent                     Serve this machine's ssh-agent
                                  (`SSH_AUTH_SOCK`) to the server's panes,
                                  asking here before each signature.
      --yes                       With `--agent`: sign without asking. Any
                                  process in any pane on that server can then
                                  use your keys while this runs, the same risk
                                  as `ssh -A`.
      --remote <[USER@]HOST[:PORT]>  Run against the phux server on another
                                  machine instead of the local socket,
                                  ssh-style: `--remote me@mini`. Same target
                                  and resolution as `phux attach --remote`: a
                                  registered host is dialed directly over
                                  QUIC or WSS, and an unregistered one is
                                  paired over your ssh trust first and
                                  remembered (except `ls`, `version`,
                                  `whoami`, `doctor`, `upload`, `download`,
                                  and calls with `--json`: these never pair
                                  and refuse unregistered hosts, naming
                                  remedies). PORT defaults to 8788. Cannot
                                  combine with `--socket`.
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket to dial (default:
                                  `$PHUX_SOCKET`)
```

## `phux forward close`

```text
Stop a forward listener, whichever client holds it

Usage: phux forward close [--remote <[USER@]HOST[:PORT]>] <ID>

Arguments:
  <ID>  The listener's ID, as `phux forward ls` prints it.

Flags:
      --remote <[USER@]HOST[:PORT]>  Run against the phux server on another
                                  machine instead of the local socket,
                                  ssh-style: `--remote me@mini`. Same target
                                  and resolution as `phux attach --remote`: a
                                  registered host is dialed directly over
                                  QUIC or WSS, and an unregistered one is
                                  paired over your ssh trust first and
                                  remembered (except `ls`, `version`,
                                  `whoami`, `doctor`, `upload`, `download`,
                                  and calls with `--json`: these never pair
                                  and refuse unregistered hosts, naming
                                  remedies). PORT defaults to 8788. Cannot
                                  combine with `--socket`.
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket to dial (default:
                                  `$PHUX_SOCKET`)
```

## `phux forward ls`

```text
List every forward listener on the server, from every client

Usage: phux forward ls [--json] [--remote <[USER@]HOST[:PORT]>]

Flags:
      --json                      Print the listeners as JSON on stdout.
      --remote <[USER@]HOST[:PORT]>  Run against the phux server on another
                                  machine instead of the local socket,
                                  ssh-style: `--remote me@mini`. Same target
                                  and resolution as `phux attach --remote`: a
                                  registered host is dialed directly over
                                  QUIC or WSS, and an unregistered one is
                                  paired over your ssh trust first and
                                  remembered (except `ls`, `version`,
                                  `whoami`, `doctor`, `upload`, `download`,
                                  and calls with `--json`: these never pair
                                  and refuse unregistered hosts, naming
                                  remedies). PORT defaults to 8788. Cannot
                                  combine with `--socket`.
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket to dial (default:
                                  `$PHUX_SOCKET`)
```

## `phux git`

```text
Read the Git checkout a pane is in

The server that owns the pane resolves the checkout from the pane's live working
directory and runs Git there, so a pane on a satellite reads that host's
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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux git branches`

```text
Local and remote-tracking branches

Usage: phux git branches [--json] <TARGET>

Arguments:
  <TARGET>  Target selector, as for `status`.

Flags:
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux git pr`

```text
The current branch's pull request and its checks, from the host's `gh`

Usage: phux git pr [--json] <TARGET>

Arguments:
  <TARGET>  Target selector, as for `status`.

Flags:
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux git show`

```text
One commit: message, files with line counts, and the patch

Usage: phux git show [--json] <TARGET> <SHA>

Arguments:
  <TARGET>  Target selector, as for `status`.
  <SHA>     A commit id or a prefix of one (4 to 64 hex digits).

Flags:
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux git status`

```text
Branch, upstream, and every changed file with line counts

Usage: phux git status [--json] <TARGET>

Arguments:
  <TARGET>  Target selector: session, session:group, session:group.pane, @id, or
            `.` (focused).

Flags:
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux give`

```text
Give back input control taken with `take`

Releases the input lease this command's connection holds. Another connection's
lease (a `phux attach --take`) is left alone: release that with its `give-input`
key or by detaching. A no-op if you do not hold the lease. TARGET is a selector.

Usage: phux give [--json] <TARGET>

Arguments:
  <TARGET>  Target selector (resolves to one pane).

Flags:
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux host`

```text
Add and manage the machines phux reaches

One namespace over both machine registries. `--role remote` (the default)
manages the servers `phux attach <name>` dials; `--role satellite` manages the
peers a federation hub dials for its users. The two registries stay separate in
config (`[[remote]]` vs `[[satellites]]`) because they encode opposite trust
directions; this verb absorbs the split into a flag.

Usage: phux host <SUBCOMMAND>

Commands:
  add       Add a machine so `phux attach NAME` reaches it
  attach    Attach to a registered remote host (same as `phux attach NAME`)
  color     Set the colour a host is drawn in, or go back to its automatic one
  disable   Disable a satellite or pause a remote without forgetting it
  discover  List the machines on this computer's Tailscale network
  enable    Enable a satellite (a running local hub dials it now), or resume a
            paused remote
  join      Join a hub as a satellite with the code `phux host ticket` printed
  ls        List registered machines from both registries [aliases: list]
  minimal   Make Minimal boxes join this hub as satellites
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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux host add`

```text
Add a machine so `phux attach NAME` reaches it

`phux host add me@mini` is all a new machine needs. Over the ssh trust you
already have it confirms phux is installed there, starts the server and keeps it
running across reboots, pairs, tries the direct routes, and registers the first
one that answers. Nothing to type by hand: no port, no token, no fingerprint.
Run it again on a registered machine to check it and repair it if it stopped
answering.

The manual form registers an endpoint you already hold credentials for: `phux
host add NAME quic://HOST:PORT --token-file PATH --cert-fingerprint FP`
(`wss://` likewise; `ssh://HOST` needs no credentials). It replaces the whole
entry, so repeat the credential flags when re-adding a name. `--role satellite`
registers a peer this hub dials for its users instead of a server you attach to.

`phux host add NAME --code LINK` registers NAME from the connect link `phux
pair` printed on the other machine, relay links included, without ssh and
without attaching. A link pasted as ENDPOINT does the same, and one pasted alone
registers under the name it carries.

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
                                 (default: 8788)
      --no-service               Start the host's server but skip installing its
                                 service unit. The server will not come back on
                                 its own after a reboot.
      --ssh-only                 Register an `ssh://HOST` entry without
                                 contacting the host at all.
      --remote-phux <PATH>       The `phux` to run on the host, for when a
                                 non-interactive ssh shell's `PATH` does not
                                 find it (a Homebrew or Nix install). It is
                                 recorded in the entry, so later attaches and
                                 renewals use it too; omitted, a re-add keeps
                                 the one recorded.
                                 (default: phux)
      --install                  Install phux on the host with the official
                                 installer when it is missing, or update it with
                                 its own `phux update` when it is older than
                                 this one, on this machine's release channel.
                                 The installer puts it in the host's
                                 `~/.local/bin`; an update keeps the host's
                                 panes.
      --accept-new-host-key      Let ssh record the host key of a machine it has
                                 never connected to
                                 (`StrictHostKeyChecking=accept-new`) instead of
                                 refusing it; a key that changed is still
                                 refused. For a host whose address something
                                 else vouches for, such as a Tailscale peer.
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
                                 the route: register the relay's
                                 `quic://RELAY:PORT` with the relay's
                                 `--cert-fingerprint`, the server's
                                 `--token-file`, and the server's
                                 `--ca-fingerprint`.
      --ca-fingerprint <SHA256>  Manual form with `--tls-server-name` on a
                                 `quic://` endpoint, and required there: the
                                 certificate authority of the server behind the
                                 relay route (`sha256:` and 64 hex digits, the
                                 `ca_fingerprint` `phux pair --relay-route`
                                 prints). Every dial runs end to end with that
                                 server inside the relayed stream, so the relay
                                 sees only ciphertext.
      --code <LINK>              Pair from a connect link instead of over ssh,
                                 registering TARGET as the name: the
                                 `https://phux.sh/connect?...` link `phux pair`
                                 prints (or its `phux://connect?...` spelling),
                                 relay links included. `-` reads the link from
                                 stdin, which keeps its token out of the process
                                 list. A link's single-use enrollment ticket
                                 must redeem, or nothing is registered. Phux
                                 Rune runs this for a link it is opened with.
      --hardware-key             Keep the client certificate's key in this Mac's
                                 Secure Enclave instead of a file, so a copy of
                                 the key file is useless anywhere else. For the
                                 ssh form and `--code`; refused, with nothing
                                 changed, on a machine without a Secure Enclave.
                                 A host added this way keeps a hardware key
                                 through later renewals.
      --session <NAME>           Session to attach on arrival (`--role remote`
                                 only). Omitted: the remote server's own
                                 last-attach memory decides.
      --disabled                 Register the entry but leave it disabled
                                 (`--role satellite` only).
      --json                     Emit stable, versioned JSON on stdout instead
                                 of the human view. On failure, stdout stays
                                 empty and stderr carries one JSON error object.
  -h, --help                     Print help

Global flags:
      --socket <PATH>            Server socket to dial (default: `$PHUX_SOCKET`)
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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux host color`

```text
Set the colour a host is drawn in, or go back to its automatic one

Every client hashes a host's name to one of eight palette colours; this
overrides that for a `[[remote]]` or `[[satellites]]` entry, or for this machine
with `--local` (`[host] color`). `auto` removes the override. A name registered
in both roles needs `--role`; an override on one role colours the name in both,
unless the other role has its own.

Usage: phux host color [FLAGS] <[NAME] COLOR>…

Arguments:
  <[NAME] COLOR>…  `NAME COLOR` for a registered host, or `COLOR` alone with
                   `--local`. COLOR is a palette id (blue, violet, magenta, sky,
                   coral, olive, slate, copper, green, navy) or `auto`.

Flags:
      --local          Colour this machine instead of a registered host.
      --role <ROLE>    Disambiguate a name present in both registries.
                       [possible values: remote, satellite]
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux host disable`

```text
Disable a satellite or pause a remote without forgetting it

A running hub drops a disabled satellite's link; a paused remote stays
registered and nothing dials it.

Usage: phux host disable [--json] <NAME>

Arguments:
  <NAME>  Registered host name.

Flags:
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux host discover`

```text
List the machines on this computer's Tailscale network

Reads the local Tailscale client (`tailscale status --json`): whether it is
signed in and connected, every other machine on the tailnet, which run an OS
phux ships for, and which are already registered. Set one up with `phux host add
DNS_NAME --name NAME --install`. Nothing is registered or contacted. `--login`
first brings the client up: it opens the macOS app, reconnects a stopped client,
or starts a browser sign-in and prints its link (`tailscale.auth_url` under
`--json`), returning once the link is known while the sign-in finishes in the
browser.

Usage: phux host discover [--login] [--json]

Flags:
      --login          Sign in to Tailscale, or reconnect it, before listing.
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux host enable`

```text
Enable a satellite (a running local hub dials it now), or resume a paused remote

Usage: phux host enable [--json] <NAME>

Arguments:
  <NAME>  Registered host name.

Flags:
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux host join`

```text
Join a hub as a satellite with the code `phux host ticket` printed

Generates a key here (it never leaves this machine), enrolls it with the code's
single-use ticket, records an `[[uplink]]` entry, and asks the running server to
dial the hub. The server keeps that connection up, redialing after any drop, and
needs no listener of its own: the hub reaches this machine's terminals through
it.

Usage: phux host join [FLAGS] <CODE>

Arguments:
  <CODE>  The `phux://satellite?...` code from the hub, or `-` to read it from
          stdin and keep it out of `ps` and shell history.

Flags:
      --mail-only      For mail and claims only: `phux mail` and `phux claim`
                       here use the hub's store, and the server never dials the
                       hub, so the hub reaches no terminal here.
      --share-only     For the share channel only: record `link = "share-only"`
                       and do not dial the hub, so the hub reaches no terminal
                       here.
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux host ls`

```text
List registered machines from both registries

With no `--role`, remotes and satellites are merged into one table with a ROLE
column; `--role` filters to one registry.

Usage: phux host ls [--role <ROLE>] [--json]

Flags:
      --role <ROLE>    Show only this registry.
                       [possible values: remote, satellite]
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux host minimal`

```text
Make Minimal boxes join this hub as satellites

A Minimal (minimal.dev) box cannot be dialed, but it reaches this machine's
loopback as `host.min.internal`. `setup` once, then every box `min session
activate` creates shows up here as `min-NAME`, its panes as `min-NAME/@N`, and
leaves when it is destroyed.

Usage: phux host minimal <SUBCOMMAND>

Commands:
  remove  Undo `setup`: stop the watcher, remove the loadout, forget every box
  setup   Make every Minimal box join this hub
  sync    Join each running box that has not joined, and forget destroyed ones
  watch   Run `sync` every few seconds until stopped; what the service runs
  help    Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux host minimal remove`

```text
Undo `setup`: stop the watcher, remove the loadout, forget every box

Running boxes keep their phux; they stop reaching this hub because their
credentials are revoked.

Usage: phux host minimal remove

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux host minimal setup`

```text
Make every Minimal box join this hub

Writes the `phux` Minimal loadout, which copies a Linux phux into each box and
starts its server, adds it to Minimal's `default_loadouts`, makes this machine's
service a federation hub, and installs a per-user service running `phux host
minimal watch`. On macOS the box binary is this phux's own version for Linux,
downloaded and signature-checked like `phux update`, and replaced when the
cached copy is a different version. Run it again after the hub's QUIC port
changes. The hub must run `[policy] mode = "paired"` with a QUIC listener on
loopback or all addresses.

Usage: phux host minimal setup [FLAGS]

Flags:
      --hub <HOST:PORT>  `HOST:PORT` boxes dial. Omitted: `host.min.internal`
                         and the port of this server's live QUIC listener.
      --min <PATH>       The `min` CLI. Omitted: `min` on `PATH`, else
                         `~/.local/bin/min`.
      --box-phux <PATH>  The Linux phux to copy into boxes, instead of this
                         version's Linux build (macOS) or this binary (Linux).
      --no-service       Skip the watcher service; run `phux host minimal watch`
                         yourself.
  -h, --help             Print help

Global flags:
      --socket <PATH>    Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux host minimal sync`

```text
Join each running box that has not joined, and forget destroyed ones

A box joins as satellite `min-NAME`, NAME being its Minimal session name, and
gets session `min-NAME` here: one pane running `min session attach` into the
box, ending when the box is destroyed. A box without phux on its `PATH`
(activated without the `phux` loadout) is skipped.

Usage: phux host minimal sync [--hub <HOST:PORT>] [--min <PATH>]

Flags:
      --hub <HOST:PORT>  `HOST:PORT` boxes dial. Omitted: `host.min.internal`
                         and the port of this server's live QUIC listener.
      --min <PATH>       The `min` CLI. Omitted: `min` on `PATH`, else
                         `~/.local/bin/min`.
  -h, --help             Print help

Global flags:
      --socket <PATH>    Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux host minimal watch`

```text
Run `sync` every few seconds until stopped; what the service runs

Usage: phux host minimal watch [FLAGS]

Flags:
      --hub <HOST:PORT>  `HOST:PORT` boxes dial. Omitted: `host.min.internal`
                         and the port of this server's live QUIC listener.
      --min <PATH>       The `min` CLI. Omitted: `min` on `PATH`, else
                         `~/.local/bin/min`.
      --interval <SECS>  Seconds between passes.
                         (default: 2)
  -h, --help             Print help

Global flags:
      --socket <PATH>    Server socket to dial (default: `$PHUX_SOCKET`)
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
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux host renew`

```text
Renew a remote's workload client certificate over ssh

Enrolls a fresh certificate the way `phux host add` does (the key is generated
here; only its CSR crosses ssh), records it in the entry, and only then revokes
the one it replaces on the far host. Nothing else about the entry changes: no
re-pairing, no service install. Certificates are issued for 90 days; dials warn
and `phux doctor` reports one within 14 days of expiry.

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
                            replaces. Refused, with nothing changed, on a
                            machine without a Secure Enclave. A host already on
                            a hardware key stays on one without this flag.
      --json                Emit stable, versioned JSON on stdout instead of the
                            human view. On failure, stdout stays empty and
                            stderr carries one JSON error object.
  -h, --help                Print help

Global flags:
      --socket <PATH>       Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux host rm`

```text
Remove a registered machine

Its token file is left in place.

With no `--role`, the name is resolved across both registries; a name registered
in both is refused until `--role` disambiguates.

Usage: phux host rm [--role <ROLE>] [--json] <NAME>

Arguments:
  <NAME>  Registered name.

Flags:
      --role <ROLE>    Which registry to remove from. Omitted: both are
                       searched.
                       [possible values: remote, satellite]
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux host ticket`

```text
Mint a one-time code a machine this hub cannot reach joins with

For a sandbox or VM behind NAT, with no listener the hub could dial. Registers
NAME as an `inbound://` satellite and prints a join code carrying this hub's
QUIC address, the CA it is pinned by, and a single-use ticket. On that machine,
`phux host join CODE` enrolls a key it keeps and dials out to this hub, which
adopts the connection as NAME's link. The hub must run `[policy] mode =
"paired"`. Revoke an unused code with `phux workload revoke t-…`, and the joined
machine with `phux host rm NAME`.

Usage: phux host ticket [FLAGS] <NAME>

Arguments:
  <NAME>  Satellite name: how this hub addresses the machine's terminals.

Flags:
      --hub <HOST:PORT>       `HOST:PORT` the satellite dials. Omitted: this
                              server's live QUIC listener, as `phux pair`
                              advertises it.
      --expires-in <MINUTES>  Minutes the code stays redeemable.
                              (default: 10)
      --mail-only             For mail and claims only: register no `inbound://`
                              entry, so this hub never reaches the machine's
                              terminals. Pair with `phux host join --mail-only`
                              there.
      --share-only            For the share channel only: `NAME` is `SHARE` or
                              `SHARE/prefix`. The hub registers no `inbound://`
                              entry and enrolls a share credential, never a
                              satellite one. Pair with `phux host join
                              --share-only` there.
      --access <ro|rw>        `ro` or `rw` for `--share-only`. Default `rw`.
      --ttl <TTL>             Lifetime of a `--share-only` grant: `Nh`, `Nm`,
                              `Ns`, or seconds. Default 1h, at most 12h. Named
                              machines pass `--no-expiry` instead.
      --no-expiry             A named `--share-only` machine lasts until
                              revoked. Refused for any other ticket.
      --json                  Emit stable, versioned JSON on stdout instead of
                              the human view. On failure, stdout stays empty and
                              stderr carries one JSON error object.
  -h, --help                  Print help

Global flags:
      --socket <PATH>         Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux host upgrade`

```text
Move registered remotes from `wss://` (or ssh) onto QUIC

For each remote, or just NAME, dials its QUIC route with the saved token and
pin: a kept direct route, else (beside the default `wss://HOST:8787`, not on
loopback) the same host on port 8788, where the server binds QUIC beside
WebSocket with the same certificate and tokens. When it answers, the entry is
rewritten to `quic://`; otherwise it is left as it was. An attach does the same
automatically, with a shorter wait; this verb is the explicit, reported form.
`phux host ls` shows each entry's transport.

Usage: phux host upgrade [--json] [NAME]

Arguments:
  [NAME]  Registered remote name. Omitted: every remote.

Flags:
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --split <SPLIT>     Split axis: `horizontal` stacks the panes, `vertical`
                          places them side-by-side.
                          [possible values: horizontal, h, vertical, v]
                          (default: horizontal)
      --ratio <RATIO>     Fraction assigned to TARGET; must be strictly between
                          0 and 1.
                          (default: 0.5)
      --projection <KEY>  Named projection to edit instead of the shared default
                          (`phux.tui.layout/v1/<session>`). Must be
                          `<prefix>.layout/v1/<session-id>` for the session both
                          selectors resolve to; at most one may be given.
      --json              Emit a schema-versioned JSON result or error.
  -h, --help              Print help

Global flags:
      --socket <PATH>     Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux kill`

```text
Kill a session, group, pane, or the server

`TARGET` uses the selector grammar (`phux help targets`): `name`, `name:N`,
`name:N.M`, `name:tag`, `@N`, `^key`, `#tag`, `.`. A selector naming a whole
session kills the session; any other is resolved client-side to a set of
Terminals, and the server kills them together.

Killing a whole session ends every member, work added meanwhile included,
deletes the session, and prints one summary line.

`--server` stops the server process instead, ending every session on it. Local
socket only: the server accepts that stop on its local socket alone, so
`--server` cannot combine with `--remote`.

Usage: phux kill [FLAGS] [TARGET]

Arguments:
  [TARGET]  What to kill (selector).

Flags:
      --server                    Stop the running server, ending every session
                                  it holds.

                                  The server exits cleanly, so a supervised one
                                  stays stopped rather than being restarted.
                                  Note that the next `phux attach`/`new` will
                                  auto-spawn a fresh server: this stops the
                                  current one, it does not disable phux.
      --idempotency-key <HEX32>   Make the kill safe to retry: a repeat with the
                                  same key (32 hex digits) answers the first
                                  kill's result and kills nothing. An `@N`
                                  target is sent as written, so a retry after
                                  the pane is gone still gets the first answer.
                                  The server must advertise `keyed_signal`.
      --yes                       Kill without asking.

                                  Without it, `phux kill TARGET` asks on a
                                  terminal, and when stdin is not one it refuses
                                  with exit 2 having sent nothing. `--server`
                                  never asks.
      --json                      Emit a schema-versioned JSON result or error:
                                  `target`, and `killed`, the members a session
                                  kill ended (`null` for a pane kill).
      --remote <[USER@]HOST[:PORT]>  Run against the phux server on another
                                  machine instead of the local socket,
                                  ssh-style: `--remote me@mini`. Same target
                                  and resolution as `phux attach --remote`: a
                                  registered host is dialed directly over
                                  QUIC or WSS, and an unregistered one is
                                  paired over your ssh trust first and
                                  remembered (except `ls`, `version`,
                                  `whoami`, `doctor`, `upload`, `download`,
                                  and calls with `--json`: these never pair
                                  and refuse unregistered hosts, naming
                                  remedies). PORT defaults to 8788. Cannot
                                  combine with `--socket`.
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket to dial (default:
                                  `$PHUX_SOCKET`)
```

## `phux launch`

```text
Start an agent integration in a new pane

Resolves INTEGRATION (a `phux launch --list` id) to its `[launch]` command from
an enabled plugin's integration template, then creates a pane running it. The
integration also gives the pane its agent name and kind automatically, with no
alias or per-shell config.

`--print` resolves and prints the argv without spawning (a server-free dry run).
Extra agent arguments follow `--`: `phux launch codex -- --model o3`.

Usage: phux launch [FLAGS] [INTEGRATION] [EXTRA]…

Arguments:
  [INTEGRATION]  Integration id to launch (from `phux launch --list`).
  [EXTRA]…       Extra arguments appended to the agent command, after `--`.

Flags:
      --list               List launchable integrations from enabled plugins and
                           exit.
      --print              Resolve and print the launch argv (and cwd) without
                           spawning a pane — a server-free dry run.
      --acp                Use the integration's declared ACP agent, never
                           terminal input.
      --session <SESSION>  Existing session that owns a native agent and its
                           guardian.
      --json               Emit stable, versioned JSON on stdout instead of the
                           human view. On failure, stdout stays empty and stderr
                           carries one JSON error object.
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
      --projection <KEY>   Legacy option; placed launch refuses named
                           projections.
  -c, --cwd <DIR>          Working directory for a `working_directory =
                           "workspace"` template. Defaults to the current
                           directory.
  -h, --help               Print help

Global flags:
      --socket <PATH>      Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux lock`

```text
Lock a tab against closing

`TAB` is `SESSION:N` (0-based) or `SESSION:NAME`. A locked tab refuses every
close until `phux unlock` unlocks it: closing the tab or its last pane, `phux
kill SESSION:N`, and every client's close keys, menus and buttons. Killing the
whole session still ends it, after the usual confirmation.

Usage: phux lock [--json] [--remote <[USER@]HOST[:PORT]>] <TAB>

Arguments:
  <TAB>  The tab: `SESSION:N` or `SESSION:NAME`.

Flags:
      --json                      Emit stable, versioned JSON on stdout instead
                                  of the human view. On failure, stdout stays
                                  empty and stderr carries one JSON error
                                  object.
      --remote <[USER@]HOST[:PORT]>  Run against the phux server on another
                                  machine instead of the local socket,
                                  ssh-style: `--remote me@mini`. Same target
                                  and resolution as `phux attach --remote`: a
                                  registered host is dialed directly over
                                  QUIC or WSS, and an unregistered one is
                                  paired over your ssh trust first and
                                  remembered (except `ls`, `version`,
                                  `whoami`, `doctor`, `upload`, `download`,
                                  and calls with `--json`: these never pair
                                  and refuse unregistered hosts, naming
                                  remedies). PORT defaults to 8788. Cannot
                                  combine with `--socket`.
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket to dial (default:
                                  `$PHUX_SOCKET`)
```

## `phux logs`

```text
Show where the logs live, or tail one

Bare `phux logs` prints the inventory: the canonical server log (every spawn
path writes it), the per-pid client logs, and the state dir that holds them —
with existence, size, and age, so a fresh machine reads "not created yet"
instead of an error. `--server` tails the server log, `--client` the newest
client log (`--pid` picks a specific one); `-f` follows and `-n` sets the tail
length. `--json` emits the inventory as a stable document.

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
      --json           Emit the path inventory as a stable JSON document instead
                       of human text. Inventory only — it cannot combine with a
                       tail.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux ls`

```text
List sessions

Queries the running server and prints one line per session: how many terminals
run, and only what needs you (an agent waiting, a failure, work a restart lost).
Sessions that need you come first; past twenty lines the quiet ones collapse
into a count. `SESSION` lists that session's terminals, exceptions first. `-l`
shows every session with its keys, lifetime, and windows, and with `SESSION`
each terminal's key, revision, and run.

Does not start a server: with no server running it reports as much and exits
non-zero (like `tmux ls`). Pass `--json` for the stable, versioned machine
shape, always complete, instead of the human text. `--all` lists every machine
at once: this one and each registered host, grouped by machine.

Usage: phux ls [FLAGS] [SESSION]

Arguments:
  [SESSION]  List this session's terminals.

Flags:
  -l, --detail                    Show keys, lifetimes, windows, and runs; never
                                  collapse.
      --json                      Emit stable, versioned JSON on stdout instead
                                  of the human view. On failure, stdout stays
                                  empty and stderr carries one JSON error
                                  object.
      --remote <[USER@]HOST[:PORT]>  Run against the phux server on another
                                  machine instead of the local socket,
                                  ssh-style: `--remote me@mini`. Same target
                                  and resolution as `phux attach --remote`: a
                                  registered host is dialed directly over
                                  QUIC or WSS, and an unregistered one is
                                  paired over your ssh trust first and
                                  remembered (except `ls`, `version`,
                                  `whoami`, `doctor`, `upload`, `download`,
                                  and calls with `--json`: these never pair
                                  and refuse unregistered hosts, naming
                                  remedies). PORT defaults to 8788. Cannot
                                  combine with `--socket`.
  -a, --all                       List this machine and every registered host
                                  (`phux host ls`), grouped by machine. Hosts
                                  are queried at once with a short deadline; one
                                  that does not answer is listed as unreachable
                                  instead of failing the listing. With `--json`
                                  the document is `phux.hosts/v1`, the shape the
                                  TUI sidebar's hosts provider reads.
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket to dial (default:
                                  `$PHUX_SOCKET`)
```

## `phux mail`

```text
Send, read, and acknowledge mail between agents

Mail lives in this host's work store beside `phux mission` tasks and survives
restarts. An agent is addressed by its pane here, `@749`, optionally labelled,
`pi@749`; anything outside a pane uses a name. On a host joined to a hub with
`phux host join`, mail and claims use the hub's store: the hub's panes are
`hub/@749`, and on the hub this host's are `NAME/@N`. `send` stores the message
and nothing more: nothing is typed into a recipient's terminal. The recipient's
harness integration takes it (`wait`, `hook-context`) and puts it in the agent's
conversation; an agent idle under a hook-only harness sees it at its next hook.
You speak as `--as`, else `$PHUX_AGENT_ADDRESS`, else your pane, else `$USER`.

`--json` prints a document whose `schema` is `phux.coord/v1`. Exit status: 0
success; 1 the message is unknown or the store failed; 2 the command line was
refused.

Usage: phux mail <SUBCOMMAND>

Commands:
  ack           Acknowledge a message, so its sender knows it was handled
  hook-context  Take unread mail and print it as a Claude Code or Grok hook
                reply
  read          Read your unread mail and mark it read
  release       Return taken mail so the next wait takes it again
  send          Store a message for each recipient
  wait          Wait for unread mail and take it for your agent's conversation
  help          Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux mail ack`

```text
Acknowledge a message, so its sender knows it was handled

Usage: phux mail ack [--as <ADDRESS>] [--json] <ID>

Arguments:
  <ID>  Message id, as `read` prints it.

Flags:
      --as <ADDRESS>   Speak as this address instead of this pane.
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --json                Emit stable, versioned JSON on stdout instead of the
                            human view. On failure, stdout stays empty and
                            stderr carries one JSON error object.
  -h, --help                Print help

Global flags:
      --socket <PATH>       Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux mail wait`

```text
Wait for unread mail and take it for your agent's conversation

For harness integrations. Returns as soon as there is mail neither read nor
taken before, or at the deadline with none. What it returns is taken: no later
`wait` or `hook-context` for this address returns it again, while `read` still
shows it unread. `text` is the mail framed for the agent, or null when there is
none.

Usage: phux mail wait [FLAGS]

Flags:
      --timeout <SECS>      Seconds to wait when there is no mail; 0 answers at
                            once. Default 300, at most 3600.
      --limit <N>           At most this many messages, oldest first. Default
                            and most 16.
      --until-stdin-closes  Give up, taking nothing, once stdin closes. A
                            harness holds stdin open for its whole life, so a
                            wait never outlives it.
      --as <ADDRESS>        Speak as this address instead of this pane.
      --json                Emit stable, versioned JSON on stdout instead of the
                            human view. On failure, stdout stays empty and
                            stderr carries one JSON error object.
  -h, --help                Print help

Global flags:
      --socket <PATH>       Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux man`

```text
Print the phux(1) manual page

Writes the manual page as roff on stdout, rendered from the same help text as
`phux <command> --help`, so it matches this build. Packages install it as
`man1/phux.1`; to read it without installing:

phux man | man -l -

Usage: phux man

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux mcp`

```text
Run the bundled MCP stdio adapter

This is a transparent launcher for the separate MCP companion binary. All
arguments are forwarded unchanged. With no arguments it serves MCP over
stdin/stdout; discovery modes include `--skill`, `--schema`, `--help`, and
`--version`.

Usage: phux mcp [ARGS]…

Arguments:
  [ARGS]…  Arguments forwarded unchanged to the MCP companion.

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux migrate`

```text
Have your coding agent bring your terminal keys into phux

Reads your tmux, zellij, Ghostty, herdr and Rex configs, translates every key
binding it can into phux config lines, and starts your agent (claude, codex or
opencode) with a strict prompt: write those lines into `phux config path`, run
`phux config check` and `phux config reload`, and report what migrated, what
replaced a phux default, which sources conflicted and what could not migrate.
Inside a phux pane the agent opens in a split to the right; elsewhere in a new
session named `migrate`.

`--print` prints the prompt instead, for any other agent. With nothing to
migrate it says so and exits 0.

Examples:
phux migrate
phux migrate --agent codex --source tmux
phux migrate --print | pbcopy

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
                         otherwise. Default: ask; without a terminal, keep
                         phux's defaults where they already match.
      --json             Emit one JSON document: the sources found, the agent,
                         the config path and what was launched (with `--print`,
                         the prompt too).
  -h, --help             Print help

Global flags:
      --socket <PATH>    Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux mission`

```text
Track tasks in the local work store

`list`, `show`, `edit`, `archive`, `restore`, and `keeper` call the work store's
keeper, which `phux mission` starts on demand. The keeper watches the phux
server and projects each bound agent's state into the task. `start` and `add
--start` dial the phux server to create the worktree session and launch the
agent. With no subcommand, prints this help.

`--json` prints a document whose `schema` is `phux.mission/v1`. Exit status: 0
success; 1 the task is missing, the revision is stale, the operation id was
reused for a different write, the task cannot be started, or the store failed; 2
the command line was refused, or a failed start left its worktree because stdin
is not a terminal.

Usage: phux mission [SUBCOMMAND]

Commands:
  add      Add a task and print its alias
  archive  Archive a task
  edit     Change a task's title or description
  keeper   Run the keeper that writes the work store
  list     List tasks
  restore  Restore an archived task
  show     Show one task
  start    Start a task in its own worktree session with an agent
  help     Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --json                      Emit stable, versioned JSON on stdout instead
                                  of the human view. On failure, stdout stays
                                  empty and stderr carries one JSON error
                                  object.
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket to dial (default:
                                  `$PHUX_SOCKET`)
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
      --json                   Emit stable, versioned JSON on stdout instead of
                               the human view. On failure, stdout stays empty
                               and stderr carries one JSON error object.
  -h, --help                   Print help

Global flags:
      --socket <PATH>          Server socket to dial (default: `$PHUX_SOCKET`)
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
      --json                      Emit stable, versioned JSON on stdout instead
                                  of the human view. On failure, stdout stays
                                  empty and stderr carries one JSON error
                                  object.
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket to dial (default:
                                  `$PHUX_SOCKET`)
```

## `phux mission keeper`

```text
Run the keeper that writes the work store

The one process that opens this state directory's work store. The other verbs
start it on demand, so it rarely needs running by hand. While a task is working
or queued, the keeper stays up and projects that task's agent into its state. It
exits after `--idle-exit` seconds without a request only when nothing is working
or queued.

Usage: phux mission keeper [--idle-exit <SECS>] [--server-socket <PATH>]

Flags:
      --idle-exit <SECS>      Seconds without a request before exiting, when no
                              task is working or queued. Default 600.
      --server-socket <PATH>  phux server socket to project from. Defaults to
                              `PHUX_SOCKET`, then this profile's socket.
  -h, --help                  Print help

Global flags:
      --socket <PATH>         Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux mission list`

```text
List tasks

Usage: phux mission list [FLAGS]

Flags:
      --repo <ID>      Only tasks for this repo id.
      --archived       List archived tasks instead of active ones.
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --json                   Emit stable, versioned JSON on stdout instead of
                               the human view. On failure, stdout stays empty
                               and stderr carries one JSON error object.
  -h, --help                   Print help

Global flags:
      --socket <PATH>          Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux mission show`

```text
Show one task

Usage: phux mission show [--json] <ALIAS>

Arguments:
  <ALIAS>  Task alias in `repo/n` form, such as `phux/3`.

Flags:
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --json                   Emit stable, versioned JSON on stdout instead of
                               the human view. On failure, stdout stays empty
                               and stderr carries one JSON error object.
  -h, --help                   Print help

Global flags:
      --socket <PATH>          Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux mv`

```text
Move a pane into another session, or beside another pane

When DEST names a session (`work`, or a session key `^ab23cd`), SOURCE becomes a
member of it and nothing else changes: its process, scrollback, and id survive,
and it is not placed in the destination's layout. Otherwise DEST is a pane:
SOURCE is collapsed out of its tree position and inserted beside it, re-parented
across sessions first when needed.

Usage: phux mv [FLAGS] <SOURCE> <DEST>

Arguments:
  <SOURCE>  Pane to move.
  <DEST>    Destination session, or the pane to place SOURCE beside.

Flags:
      --split <SPLIT>     Split axis beside a destination pane: `horizontal`
                          stacks the panes, `vertical` places them side-by-side.
                          [possible values: horizontal, h, vertical, v]
                          (default: horizontal)
      --ratio <RATIO>     Fraction assigned to a destination pane; must be
                          strictly between 0 and 1.
                          (default: 0.5)
      --projection <KEY>  Named projection(s) to edit instead of the shared
                          default, for a move beside a pane. A same-session move
                          takes at most one KEY; a cross-session move takes two
                          (source and destination) or none.
      --json              Emit a schema-versioned JSON result or error.
  -h, --help              Print help

Global flags:
      --socket <PATH>     Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux native`

```text
Run one terminal in a native emulator window

Ctrl-] detaches; the server-owned process survives.

Usage: phux native <SUBCOMMAND>

Commands:
  attach  Reattach an exact local terminal; never selects a focused pane
  create  Create a distinct terminal in a shared persistent session and display
          it
  help    Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux native attach`

```text
Reattach an exact local terminal; never selects a focused pane

Usage: phux native attach <TARGET>

Arguments:
  <TARGET>  Exact terminal address, as printed by `phux ls omarchy` (for example
            @3).

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux native create`

```text
Create a distinct terminal in a shared persistent session and display it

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
      --socket <PATH>      Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux new`

```text
Create a session and attach to it

Creates the named session if it does not already exist, then attaches.
Auto-starts a server if none is running. A name already in use is an error; omit
the name to take the configured `session-name-template`, disambiguated with
fresh `${random-name}` picks when the template draws one, then a numeric suffix.

The session is persistent, named or not: it stays, empty, after its last tab
closes or its last process exits, until `phux rm` or `phux kill` deletes it.
`--ephemeral` makes it end with its last process instead, like the session bare
`phux` starts.

With `--json`, creates the session *without* attaching and prints the seed
pane's id as JSON instead. This neither attaches nor resizes, and the create is
atomic server-side (no attach race). `--json` requires an explicit `-s NAME`,
and a name already in use is an error (create-only, never create-or-attach).

Usage: phux new [FLAGS] [NAME] [-- COMMAND]…

Arguments:
  [NAME]         Session name. `phux new work` creates a session named "work".
                 Omitted ⇒ the `session-name-template` (default: the cwd
                 basename), redrawn if it uses `${random-name}` and the pick is
                 taken, then disambiguated with a numeric suffix.
  [-- COMMAND]…  Command (and arguments) to run in the seed pane instead of the
                 default shell. Must follow `--`: `phux new work -- htop`.

Flags:
  -s, --session <SESSION>         Session name in flag form — equivalent to the
                                  positional NAME, and the form required by
                                  `--json`. An error if it conflicts with NAME.
  -c, --cwd <CWD>                 Working directory for the seed pane.
      --json                      Emit stable, versioned JSON on stdout instead
                                  of the human view. On failure, stdout stays
                                  empty and stderr carries one JSON error
                                  object. Requires an explicit `-s NAME` (a
                                  positional NAME is not enough).
  -e, --env <KEY=VALUE>           Environment assignment for the seed process.
                                  Repeat for multiple variables. Headless
                                  `--json` mode only.
      --idempotency-key <HEX32>   Make the create safe to retry: a repeat with
                                  the same key (32 hex digits) answers the first
                                  create's result instead of failing on the
                                  name. Headless `--json` mode only.
      --remote <[USER@]HOST[:PORT]>  Run against the phux server on another
                                  machine instead of the local socket,
                                  ssh-style: `--remote me@mini`. Same target
                                  and resolution as `phux attach --remote`: a
                                  registered host is dialed directly over
                                  QUIC or WSS, and an unregistered one is
                                  paired over your ssh trust first and
                                  remembered (except `ls`, `version`,
                                  `whoami`, `doctor`, `upload`, `download`,
                                  and calls with `--json`: these never pair
                                  and refuse unregistered hosts, naming
                                  remedies). PORT defaults to 8788. Cannot
                                  combine with `--socket`.
      --empty                     Create the session with no process. It is
                                  persistent, so it stays until `phux rm` or
                                  `phux kill` deletes it. Without `--json` the
                                  new session is attached and shows an empty
                                  state; open a window from there.
      --ephemeral                 Make the session ephemeral: it ends when its
                                  last process exits.
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket to dial (default:
                                  `$PHUX_SOCKET`)
```

## `phux notify`

```text
Post a note for a pane.

Rune and the TUI show the note as a toast. When the pane is out of sight, a
`warn` or `error` note also raises a system notification. Each note replaces the
pane's last one, so a progress note can be updated in place. Inside a pane the
note is about that pane; elsewhere, the focused pane.

Examples:
phux notify "formatted 3 files"
phux notify --level error "build failed" "3 errors in src/lib.rs"
phux notify --pane @4 "deploy 90%"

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
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux notify-mode`

```text
Set a pane's notify mode.

`unread-only` keeps the pane's state, badges and counts but raises no toast,
sound or system notification. `off` also leaves it out of counts such as the
Dock's. `on` restores notifications. The server keeps the mode, so every client
honours it, and it survives upgrades and restarts. A session, group or tag
target sets every pane it holds now.

Examples:
phux notify-mode @4 off
phux notify-mode work unread-only
phux notify-mode '#watchers' on

Usage: phux notify-mode [--json] <TARGET> <MODE>

Arguments:
  <TARGET>  The pane, or the session, group or tag whose panes to set.
  <MODE>    The mode.
            [possible values: on, unread-only, off]

Flags:
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux omarchy`

```text
Fit phux into an Omarchy desktop

`setup` makes phux at home on Omarchy (<https://omarchy.org>): its keys match
Omarchy's tmux config (Ctrl+Space prefix, Alt+Enter splits, Alt+1..9 tabs), its
colours follow the Omarchy theme and repaint when you switch, Super+Ctrl+Return
opens it, Super+Ctrl+K lists its keys, its server starts with the desktop
session, and Omarchy's menu offers Install > AI > Phux Rune. `remove` undoes all
of it; your own config.toml keeps winning throughout.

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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux omarchy remove`

```text
Undo `setup`: restore the previous distro and theme selection

Also deletes the hook, the layer, and the marked Hyprland blocks.

Usage: phux omarchy remove [--dry-run]

Flags:
      --dry-run        Print what would change without writing anything.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux omarchy setup`

```text
Put phux in place on this Omarchy desktop

Safe to run again.

Installs a distro layer with Omarchy's tmux keys and selects it (a distro you
had selected stays underneath), follows Omarchy's current theme unless your
config already picks one, adds a theme hook under
`~/.config/omarchy/hooks/theme-set.d/`, and adds a marked block to
`~/.config/hypr/bindings.lua` and `autostart.lua` that rebinds Super+Ctrl+Return
and Super+Ctrl+K to phux and starts its server. Text outside the marked blocks
is never touched.

Usage: phux omarchy setup [--dry-run]

Flags:
      --dry-run        Print what would change without writing anything.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux omarchy status`

```text
Show which parts of the Omarchy integration are in place

Usage: phux omarchy status [--json]

Flags:
      --json           Emit a stable JSON document instead of human text.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux on`

```text
Run a local command on each matching live pane event.

Example: phux on bell --target @7 -- ./notify 'build pane'

Pass the command as argv after `--`; phux does not invoke a shell. Each
invocation gets one `phux watch --json` line on stdin and has 30 seconds to
finish. Commands run one at a time with only PATH inherited. Run `on` against
the server that owns the pane and has an event journal. A gap, disconnect, or
command failure stops the subscription; no automatic replay.

Usage: phux on [--target <TARGET>] <EVENT> <-- COMMAND>…

Arguments:
  <EVENT>        Exact journal event name from `phux watch`; metadata and gap
                 notices are not dispatched.
  <-- COMMAND>…  The executable and its literal arguments.

Flags:
      --target <TARGET>  Target selector. Omit for the most-recently-focused
                         session.
  -h, --help             Print help

Global flags:
      --socket <PATH>    Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux open-url`

```text
Open a link on the machine of the person typing in this pane.

Run inside a phux pane. The attached client that last typed here asks its user,
showing the whole link; only http and https links are asked about. Exits 0 once
the link is opened, 1 when it was not: declined, unanswered for 60 seconds, or
no attached client can ask.

`[defaults] browser-shim` makes panes' programs use it.

Example:
phux open-url https://phux.sh

Usage: phux open-url <URL>

Arguments:
  <URL>  The link.

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux organize`

```text
Put every pane in the session it belongs in

Groups panes into sessions by repository and task: panes in Intake or a
catch-all session join the session for their repository, a repository with no
session gets one, and a numbered session holding one repository takes its name.
With `SESSION`, only that session's panes move. The Jev model judges each pane
when `TYPESAFE_API_KEY` is set or `organize.jev-key-command` prints a key (only
names, titles, directories, and repositories are sent, never screen contents);
otherwise, or with `--offline`, repository matching decides. A pane already in
its repository's session never leaves it, and a judgment below
`--min-confidence` moves nothing. Moves change membership only; every process
keeps running. `--undo` reverses the last run.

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
      --json                Emit a schema-versioned JSON result or error.
  -h, --help                Print help

Global flags:
      --socket <PATH>       Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux pair`

```text
Mint, rotate, revoke, list, or prune remote credentials

With no subcommand, mint one credential into the server's store and print its
stable ID, one-time bearer secret, and certificate fingerprint. On a terminal
the connect link is followed by a scannable QR of it (`--no-qr` leaves it out).
Both forms include phone enrollment when a QR is shown; they refuse before
minting if the phone cannot enroll. `--qr` is the camera form: a large terminal
QR and a clear expiry line, with the bearer and connect link omitted from the
text (they exist only inside the QR). `--secret-file PATH` is the off-camera
pre-pair: the bearer is written to a new mode-0600 file and is not printed.
`--json` still prints the bearer for `phux host add` and cannot combine with
`--qr` or `--secret-file`. `ls` lists ids with mint time, last seen, and revoked
status; `prune --unused-for DURATION` revokes idle credentials; `rotate`
replaces the bearer with a bounded overlap; `revoke` denies all generations on
future connections. These operations update the store directly and take effect
without restarting the server.

Minting first asks the running server (`--socket`) which remote listeners it has
bound, and mints nothing when none would accept the credential: no server, no
bound listener, `--host` with no wss listener, or `--qr` with no address a
device can dial. On a tailnet with `MagicDNS` the link names the host's
`MagicDNS` name rather than its tailnet address. `--relay-route` mints for a
relay route instead, which needs the server to answer but no bound listener.
When nothing is bound because `[policy] mode` is unset, a terminal asks once
whether to write `mode = "paired"` and restart the server (panes are kept).
`--json`, and a run whose stdin is not a terminal, do not ask. `--enable`
answers yes without a prompt. A mode that is already set is left as it is; that
refusal names `--listen` or `--quic`. `ls`, `prune`, `rotate`, and `revoke` only
edit the store and need no server.

Usage: phux pair [FLAGS] [SUBCOMMAND]

Commands:
  ls      List stored credentials: id, minted, last seen, status, and expiry
  prune   Revoke credentials unused for at least DURATION
  revoke  Revoke every generation of a credential for new connections
  rotate  Replace a credential's bearer secret with a bounded overlap
  help    Print this message or the help of the given subcommand(s)

Flags:
      --tokens <PATH>        Versioned credential store to update. Defaults to
                             `PHUX_WS_TOKENS`.
      --cert <PATH>          Server certificate PEM, used to print the pairing
                             fingerprint. Defaults to `PHUX_WS_TLS_CERT`.
      --qr                   Render the pairing link as a camera-sized terminal
                             QR and do not print the bearer or the link. The QR
                             is the largest scale that fits the terminal width.
                             The expiry line says when the credential stops
                             working, or that it does not expire. Needs a server
                             address: pass `--host`, or let it derive one from
                             the running server's bound wss listener. Also
                             includes a single-use phone enrollment ticket (as
                             `--enroll` does): needs a device-dialable QUIC
                             listener and a server certificate issued by its
                             workload CA. Refused before minting if any of these
                             are missing. Cannot combine with `--json`, which
                             prints the bearer.
      --secret-file <PATH>   Write the bearer and connect link to PATH (mode
                             0600, created anew) and do not print them. PATH
                             must not already exist. This is the off-camera
                             pre-pair: the filmed terminal never shows the
                             token. Cannot combine with `--json`, which prints
                             the bearer.
      --expires <DURATION>   Absolute expiry for the minted credential (`30d`,
                             `24h`, `15m`, `45s`, or a bare number of seconds),
                             from 1 second through 30 days; any device may use
                             it until then. Omitted: a printed link (and a
                             `--json --enroll` mint) is single use: unused after
                             ten minutes it stops working, and the device that
                             pairs first keeps it until it is revoked. A plain
                             `--json` mint does not expire. The human output
                             always states which of those is true. Admission
                             fails after the instant; revocation still works.
      --reusable             Mint a credential any device may use until it is
                             revoked, instead of a single-use link.
      --no-qr                Do not render the QR a terminal mint prints beneath
                             the connect link by default. The link is still
                             printed as text.
      --host <HOST:PORT>     Server address (`host:port`, or a full
                             `ws://`/`wss://` URL) to embed in the connect link
                             so it is fully self-contained; the running server
                             must have a wss listener bound behind it. Omitted:
                             the address its wss listener is bound to (an
                             overlay address for a `0.0.0.0`/`::` bind); with no
                             such address no link is printed (the device enters
                             the address itself).
      --name <NAME>          Human-readable server name to embed in the connect
                             link, shown by the device in its server list.
                             Omitted: this machine's name, its `MagicDNS` short
                             name when the link dials by it, else its host name.
      --json                 Emit the mint, rotation, revocation, list, or prune
                             result as JSON on stdout. `phux host add` consumes
                             the mint document over ssh.
      --replace-token <HEX>  When minting, revoke any live credential whose
                             bearer matches this hex token first. `phux host
                             add` passes the previously enrolled token so
                             re-enrollment does not leave abandoned live
                             credentials.
      --relay-route <ROUTE>  Mint for a relay route instead of a listener: the
                             connect link dials the `[[connector]]` relay this
                             server tunnels to, pins the relay's certificate,
                             and names ROUTE as its TLS server name (the route
                             `phux relay pair --route` enrolled). Needs a
                             running server but no bound listener; the link
                             reaches the server while its connector holds the
                             route.
      --relay <HOST:PORT>    The `[[connector]]` relay (its `relay =
                             "HOST:PORT"`) a `--relay-route` link dials. Needed
                             only when several are configured.
      --enroll               Also mint a single-use enrollment ticket into the
                             link, so a device without ssh (a phone) enrolls a
                             workload certificate for a key it generates and
                             keeps. Needed to reach a server in `paired` policy
                             mode. Every link a terminal mint prints, QR or not,
                             implies this, including through a relay; `--json`
                             needs it spelled out. The ticket expires in ten
                             minutes. With `--relay-route` the device enrolls
                             end to end through the relay.
      --no-enroll            Leave the enrollment ticket out of the link, for a
                             device that is already enrolled.
      --enable               When no remote listener is bound because `[policy]
                             mode` is unset, write `mode = "paired"` and restart
                             the server (`phux upgrade`, panes kept) without
                             asking. On a terminal, `phux pair` asks once and
                             this flag is the yes. With no terminal, or with
                             `--json`, and without this flag, pairing refuses in
                             one line that names this flag and the setting. A
                             listener that is already bound is left alone, and a
                             mode that is already set is not rewritten.
  -h, --help                 Print help

Global flags:
      --socket <PATH>        Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux pair ls`

```text
List stored credentials: id, minted, last seen, status, and expiry

Usage: phux pair ls

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
      --tokens <PATH>  Versioned credential store to update. Defaults to
                       `PHUX_WS_TOKENS`.
      --json           Emit the mint, rotation, revocation, list, or prune
                       result as JSON on stdout. `phux host add` consumes the
                       mint document over ssh.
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
      --socket <PATH>          Server socket to dial (default: `$PHUX_SOCKET`)
      --tokens <PATH>          Versioned credential store to update. Defaults to
                               `PHUX_WS_TOKENS`.
      --json                   Emit the mint, rotation, revocation, list, or
                               prune result as JSON on stdout. `phux host add`
                               consumes the mint document over ssh.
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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
      --tokens <PATH>  Versioned credential store to update. Defaults to
                       `PHUX_WS_TOKENS`.
      --json           Emit the mint, rotation, revocation, list, or prune
                       result as JSON on stdout. `phux host add` consumes the
                       mint document over ssh.
```

## `phux pair rotate`

```text
Replace a credential's bearer secret with a bounded overlap

Usage: phux pair rotate [--overlap-seconds <SECONDS>] <CREDENTIAL_ID>

Arguments:
  <CREDENTIAL_ID>  Stable credential ID printed when the credential was minted.

Flags:
      --overlap-seconds <SECONDS>  Seconds the previous generation remains
                                  valid. Its existing absolute expiry still
                                  wins when it is sooner; an already-expired
                                  credential cannot be rotated. Live sessions
                                  still on the previous generation are
                                  disconnected when the overlap ends.
                                  (default: 300)
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket to dial (default:
                                  `$PHUX_SOCKET`)
      --tokens <PATH>             Versioned credential store to update. Defaults
                                  to `PHUX_WS_TOKENS`.
      --json                      Emit the mint, rotation, revocation, list, or
                                  prune result as JSON on stdout. `phux host
                                  add` consumes the mint document over ssh.
```

## `phux paste`

```text
Paste text into a pane.

Delivers the payload as ONE paste event to the resolved pane (`ROUTE_INPUT`), so
the live pane is neither attached nor resized. When the pane's program has
bracketed paste (DEC mode 2004) switched on, the server wraps the payload in
paste markers and the program receives it as a single block — auto-indent stays
off and multiline text arrives intact. Without the mode, the raw bytes are
delivered as if typed.

A paste INSERTS; it does not SUBMIT. Paste-aware shells and REPLs buffer the
block until a real Enter — follow with `phux send-keys TARGET Enter` to run what
you pasted.

TEXT is the payload; omit it to read the payload from stdin. Payloads are
trusted by default (you vouch for content you composed); `--untrusted` opts into
the server's safety gate.

Examples:
phux paste demo 'SELECT count(*) FROM users;'
git diff | phux paste review

Usage: phux paste [--untrusted] [--json] <TARGET> [TEXT]

Arguments:
  <TARGET>  Target selector: session, session:group, session:group.pane, @id, or
            `.` (focused). `=` is unsupported by headless commands.
  [TEXT]    Text to paste. Omit to read the payload from stdin.

Flags:
      --untrusted      Mark the payload untrusted: the server classifies it and
                       the pane's untrusted-paste policy (reject by default) may
                       silently drop an unsafe payload — e.g. anything
                       multiline. Without this flag the paste is trusted and
                       forwarded verbatim.
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux perf`

```text
Show the server's performance telemetry

Reads the always-on latency histograms, throughput counters, and process figures
the server keeps about itself (`GET_PERF`) and prints them as a table grouped by
pipeline stage: `pty.*` (child output arriving), `echo.server` (input to first
output on the same pane), `tick.*` and `pump.*` (fan-out to clients), `wire.*`
(socket writes), `cmd.*` / `attach.*` (control plane), and `consumer.*`
(per-client backpressure). Without `--watch` the numbers cover the server's
lifetime; with `--watch SECS` the verb polls and prints each interval on its
own, so counters become rates and a stall shows up in the second it happened.
Does not start a server.

`phux perf trace` records a span trace of the server for Perfetto; `phux perf
alloc on|off` switches its heap accounting.

Usage: phux perf [FLAGS] [SUBCOMMAND]

Commands:
  alloc  Switch the server's heap accounting on or off
  trace  Record a span trace of the server and save it as Chrome trace JSON
  help   Print this message or the help of the given subcommand(s)

Flags:
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
      --watch <SECS>   Poll every SECS seconds and print each interval as a
                       delta.
      --reset          Zero the server's metrics after each snapshot.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --seconds <SECS>  Seconds to record.
                        (default: 5)
  -o, --out <PATH>      Copy the trace here as well.
      --json            Emit stable, versioned JSON on stdout instead of the
                        human view. On failure, stdout stays empty and stderr
                        carries one JSON error object.
  -h, --help            Print help

Global flags:
      --socket <PATH>   Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux pick`

```text
Offer a list and print the item chosen.

Items are the arguments, else stdin's lines. The list is drawn on this terminal,
where you type an item or its number and Enter. Inside a phux pane it is also
raised as a `phux-ask` question, so a client's question card (or `phux agent
answer`) can answer it; at most 16 items go to the card. The choice is printed
on stdout and the exit code is 0; Escape, Ctrl-C or Ctrl-D cancel with exit 1.
With no terminal (/dev/tty) it exits 2.

Examples:
git branch --format='%(refname:short)' | phux pick --prompt Branch
host=$(phux pick mini macbook powerhouse-1)

Usage: phux pick [--prompt <TEXT>] [ITEMS]…

Arguments:
  [ITEMS]…  Items to choose from. Omit to read one per line from stdin.

Flags:
      --prompt <TEXT>  The question shown above the list.
                       (default: Pick one)
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux play`

```text
Play a recording back as a live pane.

Creates a new Terminal whose PTY is fed from FILE, then prints its id. The
result is an ordinary pane: attach it, `phux snapshot` it, `phux resize` it,
watch it from an agent, or `phux kill` it. It is not a viewer for your own shell
— for that, `asciinema play FILE` is the right tool and needs no server.

TARGET says WHERE the pane goes: the playback pane is created beside it,
splitting its window. TARGET is never written to, and no flag makes playback
take over a pane that already has a shell in it. The default is `.`, the focused
pane.

The pane is resized to the recording's own grid first, and to each resize the
recording contains, so lines wrap where they wrapped when it was captured;
--no-fit leaves the grid alone. When the recording ends the pane holds its final
frame until you kill it, so nothing races the last byte; --close ends the pane
instead.

Examples:
phux play demo.cast
phux play demo.cast work:1.0 --speed 2
phux play demo.cast --loop --idle-limit 0.5 --json

Usage: phux play [FLAGS] <FILE> [TARGET]

Arguments:
  <FILE>    The .cast file to play.
  [TARGET]  Selector for the pane the playback pane is created beside. Defaults
            to `.` (the focused pane). Never written to.

Flags:
      --speed <N>          Playback rate. 1 is real time, 2 is twice as fast,
                           0.5 half speed. Between 0.01 and 100; no events are
                           ever dropped.
                           (default: 1)
      --idle-limit <SECS>  Collapse any pause longer than SECS down to SECS.
                           Defaults to the idle limit the recording itself
                           declares; 0 plays the raw timeline.
      --loop [N]           Repeat the recording. Bare `--loop` repeats until the
                           pane is killed; `--loop N` plays it N times.
      --split <SPLIT>      Placement axis: `horizontal` stacks the panes,
                           `vertical` places them side-by-side.
                           [possible values: horizontal, h, vertical, v]
                           (default: horizontal)
      --ratio <RATIO>      Fraction of the split retained by TARGET.
                           (default: 0.5)
      --no-fit             Leave the pane's grid alone instead of fitting it to
                           the recording's. Output wider than the pane will
                           wrap.
      --close              Close the pane when playback ends, instead of holding
                           the final frame until it is killed.
      --json               Emit stable, versioned JSON on stdout instead of the
                           human view. On failure, stdout stays empty and stderr
                           carries one JSON error object.
  -h, --help               Print help

Global flags:
      --socket <PATH>      Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux plugin`

```text
Manage plugin manifests in the config

Validates `phux-plugin.toml` and edits `[[plugins]]` entries. `enable` and
`disable` also ring the config-reload doorbell so a running server starts or
stops that plugin's `[[startup]]` sidecars. The other subcommands only edit the
file.

Usage: phux plugin <SUBCOMMAND>

Commands:
  disable   Disable a configured plugin by id
  enable    Enable a configured plugin by id
  install   Fetch, build, validate, and link a plugin package
  link      Add or update a manifest entry in `config.toml`
  list      List configured plugin manifests [aliases: ls]
  log       Show recent plugin action and hook runs, oldest first
  new       Write a minimal plugin directory
  unlink    Remove a configured plugin by id [aliases: rm, remove]
  update    Re-fetch, rebuild, and revalidate installed plugins
  validate  Validate one manifest, or every configured manifest when omitted
  help      Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux plugin disable`

```text
Disable a configured plugin by id

Usage: phux plugin disable [--json] <ID>

Arguments:
  <ID>  Plugin id from its manifest.

Flags:
      --json           Emit a stable JSON document instead of human text.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux plugin enable`

```text
Enable a configured plugin by id

Usage: phux plugin enable [--json] <ID>

Arguments:
  <ID>  Plugin id from its manifest.

Flags:
      --json           Emit a stable JSON document instead of human text.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux plugin install`

```text
Fetch, build, validate, and link a plugin package

REF is chosen in this order. An existing local directory is copied. An existing
local file whose name ends in `.tar`, `.tar.gz`, or `.tgz` is extracted with the
system `tar`; any other existing file is an error. A git URL (`https://…`,
`git@…`, `file://…`) is cloned as given with the system `git`. `owner/repo` or
`owner/repo/sub/dir` that is not an existing path is GitHub shorthand: phux
clones `https://github.com/owner/repo` and, when more segments follow the repo,
uses them as the plugin subdirectory. Nothing is contacted except that clone.

An existing local path wins over shorthand. `./foo/bar`, `../foo`, an absolute
path, a `~` path, a trailing slash, and a `.` or `..` segment are always local
paths, never shorthand. When a reference matches both, the local path is chosen
and the message says so. `--rev` is the branch or tag for a git URL or
shorthand. `--subdir` selects the subdirectory of a git clone; passing it when
the reference already names a subdirectory is an error that names both, and
neither is chosen.

The package lands under the managed plugins directory
(`$XDG_DATA_HOME/phux/plugins`, else `~/.local/share/phux/plugins`), its
manifest `[[build]]` steps for this platform run with a bounded timeout and
captured output, the manifest is validated (including the `min_phux_version`
gate), and the result is linked into `config.toml` like `phux plugin link`.
Provenance (ref, branch, subdirectory, resolved commit) is recorded in the
managed directory's `plugins.lock` so `phux plugin update` can re-fetch it.

Usage: phux plugin install [FLAGS] <REF>

Arguments:
  <REF>  Git URL, local path, or GitHub `owner/repo[/subdir]`.

Flags:
      --rev <REV>      Branch, tag, or full 40-character commit SHA (git sources
                       only).

                       A commit SHA is fetched and checked out, then pinned. A
                       short SHA is fetched when the server can resolve it.
      --subdir <PATH>  Subdirectory of a git clone that holds
                       `phux-plugin.toml`.

                       For a git URL this is the only way to name a
                       subdirectory. `owner/repo/sub/dir` already names one;
                       passing both is an error.
      --disabled       Install and link the plugin but leave it disabled.
      --yes            Run remote `[[build]]` steps without a confirmation
                       prompt.

                       A git install or update whose manifest has build steps
                       asks on a terminal and refuses otherwise. Steps that
                       match the hash stored at the last approval do not ask
                       again. A local directory or tarball does not ask.
      --json           Emit a stable JSON document instead of human text.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux plugin link`

```text
Add or update a manifest entry in `config.toml`

Usage: phux plugin link [--disabled] [--json] <MANIFEST>

Arguments:
  <MANIFEST>  Path to a `phux-plugin.toml` file, or a directory containing one.

Flags:
      --disabled       Register the plugin but leave it disabled.
      --json           Emit a stable JSON document instead of human text.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux plugin list`

```text
List configured plugin manifests

Usage: phux plugin list [--json]

Flags:
      --json           Emit a stable JSON document instead of human text.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux plugin log`

```text
Show recent plugin action and hook runs, oldest first

Every plugin action run (a TUI keybinding, `phux config run`, the MCP tool) and
every server hook run appends one record to a bounded log in the state directory
(`plugin-runs.jsonl`): the newest 100 runs, each with its exit status, duration,
and the last 4 KiB of stdout and stderr. Failed runs show the tail of their
output. Sidecar lifecycle lines (start, restart, give-up, stop) are in that same
file. `--startup` prints the sidecar's own log file instead.

Usage: phux plugin log [FLAGS]

Flags:
  -n, --limit <NUM>    How many of the newest runs to show; 20 when omitted.
                       With `--startup`, how many log lines to print; 200 when
                       omitted.
      --failed         Show only runs that did not exit 0.
      --json           Emit a stable JSON document instead of human text.
      --startup [ID]   Print a `[[startup]]` sidecar log instead of the run
                       ring.

                       Bare `--startup` prints every sidecar log. `--startup ID`
                       selects one: a plugin id, a startup id, or
                       `plugin-id/startup-id`.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux plugin new`

```text
Write a minimal plugin directory

NAME is the plugin id (`hello`, `com.example.tools`). It is also the manifest
`name` and, unless `--dir` is set, the directory created in the working
directory. The manifest sets `version` to `0.1.0` and `min_phux_version` to this
phux, and declares one example action plus one `pane-exit` hook. The action runs
`scripts/hello.sh`. A README is included. A directory that already contains
files is refused and left unchanged. The result passes `phux plugin validate`
and `phux plugin link`.

Usage: phux plugin new [--dir <PATH>] [--json] <NAME>

Arguments:
  <NAME>  Plugin id. Also the manifest name and the default directory.

Flags:
      --dir <PATH>     Directory to write. Created when missing. Refused when it
                       exists and is not empty.
      --json           Emit a stable JSON document instead of human text.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux plugin unlink`

```text
Remove a configured plugin by id

Usage: phux plugin unlink [--json] <ID>

Arguments:
  <ID>  Plugin id from its manifest.

Flags:
      --json           Emit a stable JSON document instead of human text.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux plugin update`

```text
Re-fetch, rebuild, and revalidate installed plugins

Reads the managed directory's `plugins.lock`, re-fetches each recorded source
(all of them, or just NAME), reruns its `[[build]]` steps, revalidates the
manifest, swaps the managed copy, and records the new resolved commit. A branch
update is accepted only when the new commit is the recorded one or a descendant
of it. A commit pinned with `--rev` stays at that SHA. `--latest` accepts a
rewritten branch or moves off a pinned commit. Changed `[[build]]` steps ask for
confirmation the same way `install` does. `config.toml` is untouched — the
linked manifest path does not move.

Usage: phux plugin update [FLAGS] [NAME]

Arguments:
  [NAME]  Plugin id to update. Omit to update every installed plugin.

Flags:
      --latest         Accept a rewritten history, or move off a commit pinned
                       with `--rev`.
      --yes            Run changed remote `[[build]]` steps without a
                       confirmation prompt.
      --json           Emit a stable JSON document instead of human text.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux plugin validate`

```text
Validate one manifest, or every configured manifest when omitted

Usage: phux plugin validate [--json] [MANIFEST]

Arguments:
  [MANIFEST]  Optional path to a `phux-plugin.toml` file or plugin directory.

Flags:
      --json           Emit a stable JSON document instead of human text.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux project`

```text
Open a project session from a trusted recipe

A project is a checkout. `open` attaches to its session, building it first from
the checkout's `.phux/project.toml` recipe (windows, panes, splits, commands,
environment, focus) when it is not running. A recipe runs only after its exact
bytes are approved on this machine (`trust`); a live session is reopened as it
is and its recipe is never rerun. `[[projects]]` entries in config.toml name
checkouts so `open NAME` works from anywhere. The session name is the one `phux
worktree` derives from the checkout path.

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
  unlink   Clear a session's project link; it groups by its repository again
  untrust  Withdraw this machine's approval of a recipe
  help     Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux project init`

```text
Write a starter `.phux/project.toml` into a checkout

Refuses to overwrite an existing recipe. The starter is approved as written;
editing it makes it untrusted until `phux project trust`.

Usage: phux project init [TARGET]

Arguments:
  [TARGET]  Project name or directory (default: the current one).

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --json           Emit a stable JSON document instead of human text.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux project link`

```text
Link a session into a named project, on any machine

The link is stored on the server that owns SESSION, so every client (desktop,
TUI, `phux ls`) sees it, and groups sessions by project name across hosts: a
link outranks the git repository a session was created in, and a link named like
a repository joins that repository's group. Relinking replaces the link; the
last writer wins. NAME is trimmed.

Usage: phux project link [--json] [--remote <[USER@]HOST[:PORT]>] <SESSION> <NAME>

Arguments:
  <SESSION>  Session name or key (`^ab23cd`).
  <NAME>     Project name (at most 256 bytes, no control characters).

Flags:
      --json                      Emit a stable JSON document instead of human
                                  text.
      --remote <[USER@]HOST[:PORT]>  Run against the phux server on another
                                  machine instead of the local socket,
                                  ssh-style: `--remote me@mini`. Same target
                                  and resolution as `phux attach --remote`: a
                                  registered host is dialed directly over
                                  QUIC or WSS, and an unregistered one is
                                  paired over your ssh trust first and
                                  remembered (except `ls`, `version`,
                                  `whoami`, `doctor`, `upload`, `download`,
                                  and calls with `--json`: these never pair
                                  and refuse unregistered hosts, naming
                                  remedies). PORT defaults to 8788. Cannot
                                  combine with `--socket`.
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket to dial (default:
                                  `$PHUX_SOCKET`)
```

## `phux project list`

```text
List the `[[projects]]` catalog and whether each session is open

Usage: phux project list [--json]

Flags:
      --json           Emit a stable JSON document instead of human text.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux project open`

```text
Attach to a project's session, building it from its recipe if absent

TARGET is a `[[projects]]` name or a directory (default: the current one);
inside git, the checkout root is used. An unapproved recipe is shown and must be
approved at the terminal; without a terminal, or with `--json`, it is refused
(exit 2) until `phux project trust`. No recipe opens one shell at the root.

Usage: phux project open [--json] [--prefer-native] [TARGET]

Arguments:
  [TARGET]  Project name or directory.

Flags:
      --json           Build the session without attaching and print a stable
                       JSON document: project, path, session, whether it was
                       created now, and the seed pane's `terminal_id`.
      --prefer-native  Use declared native SDK integrations when the trusted
                       recipe names them explicitly; raw terminal commands
                       remain terminal commands.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux project status`

```text
Report whether a recipe is approved: exit 0 trusted, 1 untrusted or absent, 2
undeterminable

Usage: phux project status [--json] [TARGET]

Arguments:
  [TARGET]  Project name or directory (default: the current one).

Flags:
      --json           Emit a stable JSON document instead of human text.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux project trust`

```text
Validate a recipe and approve its exact bytes on this machine

The approval covers every worktree of the same repository and ends the moment
one byte of the recipe changes.

Usage: phux project trust [TARGET]

Arguments:
  [TARGET]  Project name or directory (default: the current one).

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux project unlink`

```text
Clear a session's project link; it groups by its repository again

Only the link is cleared, never the free-text project a recipe or archive
recorded.

Usage: phux project unlink [--json] [--remote <[USER@]HOST[:PORT]>] <SESSION>

Arguments:
  <SESSION>  Session name or key (`^ab23cd`).

Flags:
      --json                      Emit a stable JSON document instead of human
                                  text.
      --remote <[USER@]HOST[:PORT]>  Run against the phux server on another
                                  machine instead of the local socket,
                                  ssh-style: `--remote me@mini`. Same target
                                  and resolution as `phux attach --remote`: a
                                  registered host is dialed directly over
                                  QUIC or WSS, and an unregistered one is
                                  paired over your ssh trust first and
                                  remembered (except `ls`, `version`,
                                  `whoami`, `doctor`, `upload`, `download`,
                                  and calls with `--json`: these never pair
                                  and refuse unregistered hosts, naming
                                  remedies). PORT defaults to 8788. Cannot
                                  combine with `--socket`.
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket to dial (default:
                                  `$PHUX_SOCKET`)
```

## `phux project untrust`

```text
Withdraw this machine's approval of a recipe

Usage: phux project untrust [TARGET]

Arguments:
  [TARGET]  Project name or directory (default: the current one).

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux rec`

```text
Record a pane and export it as an asciinema cast, an animated GIF, or an APNG.

TARGET is a selector (default: the focused pane). Recording one pane is a pure
observer: it does not attach the session and never resizes the pane, so it is
safe to run against a live session someone is using.

--composited records the whole session the way `phux --rec` does (tiled panes,
dividers, status bar, sidebar) into a virtual viewport. It attaches with a zero
size vote, so real panes keep their size. --size is pixels of the recording face
(Spleen 8x16); 1920x1080 is 240x67 cells and is the default.

The format follows the output extension (.cast, .gif, .png, .apng); pass
--format to override. Use --from to re-render an existing recording without
capturing anything. --speed-marked and --marker-labels apply when rendering a
GIF or APNG; the .cast keeps original timing and asciicast `m` markers.

`phux rec mark LABEL` posts a marker to every recording in progress (the same
event as the `rec-mark` action during `phux --rec`).

Examples:
phux rec -o demo.gif
phux rec work:1.0 -o demo.cast --duration 30
phux rec --composited work --size 1920x1080 -o demo.cast
phux rec --from demo.cast -o demo.gif --speed-marked 2 --marker-labels
phux rec mark "label"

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
      --duration <SECS>        Stop after SECS of recording (default: until
                               Ctrl-C or the pane exits).
      --fps <FPS>              Animation sample rate for GIF/APNG output.
                               (default: 10)
      --idle-limit <SECS>      Collapse any pause longer than SECS down to SECS.
                               0 disables.
                               (default: 2.0)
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
      --json                   Emit stable, versioned JSON on stdout instead of
                               the human view. On failure, stdout stays empty
                               and stderr carries one JSON error object.
  -h, --help                   Print help

Global flags:
      --socket <PATH>          Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux rec mark`

```text
Post an asciicast marker to every recording in progress

Usage: phux rec mark [--json] <LABEL>

Arguments:
  <LABEL>  Label stored on the marker. At most 256 characters; empty is allowed.

Flags:
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --json           Emit a schema-versioned JSON result or error.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux relay`

```text
Run a relay, enroll routes, or connect a server to one

The relay is a separate rendezvous process for reaching a phux server that
cannot accept inbound connections: the server dials OUT to the relay and
registers a tunnel for a named route, remote consumers dial IN naming that
route, and the relay splices the two as opaque bytes — it never reads what
crosses. On the relay, `run` serves in the foreground and `pair` enrolls a route
name and mints the token the server's tunnel authenticates with; on the server,
`connect` hands that token to its `[[connector]]`. Relay state (the route-token
store and a self-signed certificate) lives at fixed paths under the phux state
directory.

Usage: phux relay <SUBCOMMAND>

Commands:
  connect  Have this machine's server dial a relay with a route's token
  pair     Enroll a route and mint (or rotate) its tunnel token
  run      Run the relay in the foreground
  help     Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --json                   Emit stable, versioned JSON on stdout instead of
                               the human view. On failure, stdout stays empty
                               and stderr carries one JSON error object.
  -h, --help                   Print help

Global flags:
      --socket <PATH>          Server socket to dial (default: `$PHUX_SOCKET`)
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
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --socket <PATH>       Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux rename`

```text
Rename a session or a pane

Reassigns `TARGET`'s human-readable name to `NEW_NAME` in one round-trip.
`TARGET` is a session name, or a pane selector (`@N`, `name:N.M`, a key
`^ab23cd`) whose label to set. The server is authoritative; attached clients
pick up the new name on their next snapshot. An unknown `TARGET`, or a session
`NEW_NAME` already in use, is an error.

Usage: phux rename [--json] [--remote <[USER@]HOST[:PORT]>] <TARGET> <NEW_NAME>

Arguments:
  <TARGET>    Current session name, or a pane selector.
  <NEW_NAME>  New name.

Flags:
      --json                      Emit stable, versioned JSON on stdout instead
                                  of the human view. On failure, stdout stays
                                  empty and stderr carries one JSON error
                                  object.
      --remote <[USER@]HOST[:PORT]>  Run against the phux server on another
                                  machine instead of the local socket,
                                  ssh-style: `--remote me@mini`. Same target
                                  and resolution as `phux attach --remote`: a
                                  registered host is dialed directly over
                                  QUIC or WSS, and an unregistered one is
                                  paired over your ssh trust first and
                                  remembered (except `ls`, `version`,
                                  `whoami`, `doctor`, `upload`, `download`,
                                  and calls with `--json`: these never pair
                                  and refuse unregistered hosts, naming
                                  remedies). PORT defaults to 8788. Cannot
                                  combine with `--socket`.
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket to dial (default:
                                  `$PHUX_SOCKET`)
```

## `phux report`

```text
Capture or list local bug reports

Bare `phux report` lists bundles under the profile state directory (newest
first; `latest` is printed first). `phux report show [ID]` prints one
`report.md` (omit ID for the newest). `phux report new` writes a
logs-and-version bundle from a shell; prefer the TUI action `report-bug` (`C-a
B`) while attached so the live session, pane, and screen are included. An agent
given a report path can `cat` it or run `phux report show`.

Usage: phux report [--json] [SUBCOMMAND]

Commands:
  new   Write a logs-and-version bundle (no live screen)
  show  Print one report
  help  Print this message or the help of the given subcommand(s)

Flags:
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux report new`

```text
Write a logs-and-version bundle (no live screen)

Prefer the TUI action (`C-a B`) while attached so the session and pane are
included.

Usage: phux report new [--json] [NOTE]…

Arguments:
  [NOTE]…  Optional free-text description of what went wrong.

Flags:
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux report show`

```text
Print one report

Omit ID to show the latest.

Usage: phux report show [--json] [ID]

Arguments:
  [ID]  Report id (`r-…`), or `latest`.

Flags:
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux resize`

```text
Set a pane's grid size, with no TTY.

The headless counterpart to resizing your terminal window: names one pane and
gives it an exact cell geometry. Nothing attaches and nothing subscribes, so the
pane is never dragged toward the 80x24 size a program with no terminal would
otherwise report.

The new size takes effect immediately, even with someone attached. It is not
permanent against an attached view: under the default `window-size = "smallest"`
policy the next attach, detach, or window resize recomputes the pane's geometry
from the attached views and overrides it. Set `window-size = "manual"` when an
explicit size must hold. Either way this verb reads the server's real size back
before exiting, and exits nonzero if it is not the one you asked for, so a
script can never mistake a delivered request for an applied one.

Examples:
phux resize demo 120x40
phux resize @7 200x50 --json

Usage: phux resize [--json] <TARGET> <COLSxROWS>

Arguments:
  <TARGET>     Target selector: session, session:group, session:group.pane, @id,
               or `.` (focused). `=` is unsupported by headless commands.
  <COLSxROWS>  New grid size, e.g. 120x40. Both axes are whole numbers of cells
               and at least 1.

Flags:
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux resource`

```text
Inspect a resource or wait for its process to exit

`show` reads one resource: kind, parent, lifecycle, how a retained process
exited, its process facts, input holder, tags, and agent record. `wait` blocks
until the resource's process ends (exit 0), reports a resource that is already
gone (exit 1), or gives up at `--timeout` (exit 124), and prints a cursor that
resumes it. `methods` lists what the resource answers on this server. None of
them attaches or resizes.

Usage: phux resource <SUBCOMMAND>

Commands:
  execution  Read or wait for one exact durable execution; outputs JSON
  methods    List the methods a resource answers on this server
  show       Show one resource: kind, lifecycle, exit, process, tags, agent
  wait       Wait until a resource's process exits
  help       Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --socket <PATH>        Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux resource methods`

```text
List the methods a resource answers on this server

Each method's verb, whether it changes state, and whether it is available here:
a method another kind owns, or one that needs a feature this server does not
advertise, is listed with the reason. Listing a method grants nothing.

Usage: phux resource methods [--json] <TARGET>

Arguments:
  <TARGET>  Target selector. A direct id (`@N`, `host/@N`) is read as given.

Flags:
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux resource show`

```text
Show one resource: kind, lifecycle, exit, process, tags, agent

Prints `key: value` lines, or with `--json` the stable document. Read-only:
never attaches or resizes. `controller` is the connection that last typed into a
pane: its client id, the name it gave itself, the route it connected by, and
whether that route is remote. It is `null` when nobody has typed or that
connection has closed. `ports` lists the TCP ports the pane's processes listen
on (`port`, `address`, `family`, `pid`); it is `null` when the server cannot
tell. Its `pid` may be seconds stale: never signal it.

Usage: phux resource show [--json] [TARGET]

Arguments:
  [TARGET]  Target selector. A direct id (`@N`, `host/@N`) is read as given.
            Omit it inside a pane to show that pane (`$PHUX_TERMINAL_ID`);
            elsewhere the default is the most-recently-focused pane.

Flags:
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux resource wait`

```text
Wait until a resource's process exits

Exit 0 when it exited (now or earlier, while the server still holds it), 1 when
it is gone (it closed unretained, or never existed), 124 at `--timeout`, 2 for a
bad argument. Race-free: an exit that happens while the wait starts is never
missed. With `--json` the document carries the outcome, the exit status or
signal, and a `cursor`; pass that cursor to `--after` to resume after a
disconnect.

Usage: phux resource wait [FLAGS] <TARGET>

Arguments:
  <TARGET>  Target selector. A direct id (`@N`) is used as given, so a resource
            that already exited can still be waited on.

Flags:
      --timeout <SECS>  Give up after this many seconds (exit 124), counted from
                        the start of the command. Default: wait forever.
      --after <CURSOR>  Resume from the cursor a previous `resource wait` or
                        `watch` printed: a close the server still holds is
                        replayed instead of read as gone. A cursor from another
                        server run is ignored.
      --json            Emit stable, versioned JSON on stdout instead of the
                        human view. On failure, stdout stays empty and stderr
                        carries one JSON error object.
  -h, --help            Print help

Global flags:
      --socket <PATH>   Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux restore`

```text
Relaunch every pane a server restart ended

Starts each pane whose process ended because the server stopped while it ran,
and each pane imported but never started, in its session, with its directory and
agent resume, through a current trusted host template. A saved raw command no
current template admits is refused and nothing runs; its line names `phux
relaunch ^KEY --approve-raw`, which prints the exact recipe for an interactive
yes. With `SESSION`, only that session's panes. Prints one summary line plus one
line per pane that was refused (`-v`: every pane).

Usage: phux restore [FLAGS] [SESSION]

Arguments:
  [SESSION]  Only this session's panes.

Flags:
  -v, --verbose        Print one line per pane, not a summary.
      --dry-run        Print what each pane would run, including an escaped OSC
                       7577 command, and change nothing.
      --json           Emit a schema-versioned JSON result or error.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux rm`

```text
Remove a stopped pane, or delete an empty session

`TARGET` is a pane selector (`@N`, `name:N.M`, a key `^ab23cd`) whose process
has ended, or a session name with no members. A pane that still runs, or a
session that still has members, is refused: stop it with `phux kill` first.

Usage: phux rm [--yes] [--json] <TARGET>

Arguments:
  <TARGET>  The pane or session to remove.

Flags:
      --yes            Remove without asking.

                       Without it, `phux rm` asks on a terminal, and when stdin
                       is not one it refuses with exit 2 having sent nothing.
      --json           Emit a schema-versioned JSON result or error.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux run`

```text
Run a command in a pane and capture its exit code.

Reports the command's exit code, output, and duration. Brackets the command with
sentinels to capture the exit status, so it drives sh, bash, zsh, and fish — and
refuses (exit 2) when a shell is not what is reading the pane, since against
`vim` or `less` the same bytes are keystrokes, not a command; `--force` skips
that precondition. The process exit code mirrors the command's — and is 125 when
`phux` gives up on `--timeout` — so `phux run … && next` composes like a shell.
The timeout is one budget for the whole run — connecting, target resolution,
input submission, and every screen read — so a server that stops answering still
ends the run on time. Input is never started after the timeout, and once started
it gets up to 2 more seconds to finish, so the pane is not left holding a
half-typed line; the diagnostic says whether nothing, all, or possibly part of
the input was delivered. Giving up does not stop the command or retract input
already delivered. TARGET is a selector (see the top-level help), resolved
client-side to one pane; the command routes to it by id (no attach, no resize).

Flags (`--timeout`, `--force`, `--json`, `--socket`) MUST precede TARGET, or
they are swallowed into the trailing command.

Examples:
phux run build "cargo test"
phux run --timeout 30 work:1.0 "cargo test"

Usage: phux run [FLAGS] <TARGET> <COMMAND>…

Arguments:
  <TARGET>    Target selector: session, session:group, session:group.pane, @id,
              or `.` (focused). `=` is unsupported by headless commands.
  <COMMAND>…  The command line: all trailing args, joined with spaces.

Flags:
      --timeout <SECS>  Give up after this many seconds (exit 125), counted from
                        the start of the command: connecting, resolving TARGET,
                        submitting the command, and every screen read share the
                        one budget; input that has started gets up to 2s more to
                        finish. Default: 600s. Pass 0 to wait indefinitely.
      --force           Skip the available-shell precondition. Types the command
                        line into the pane whatever is running there.
      --json            Emit stable, versioned JSON on stdout instead of the
                        human view. On failure, stdout stays empty and stderr
                        carries one JSON error object.
  -h, --help            Print help

Global flags:
      --socket <PATH>   Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux runtime-info`

```text
Inspect this binary's protocol and capabilities

Usage: phux runtime-info [--json]

Flags:
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux seen`

```text
Clear a pane's unseen mark.

The server marks a pane when it prints, rings its bell, or its agent finishes
while no client reports showing it. `phux ls --json` lists the mark as `unseen`.
Clearing it clears it on every client. A session, group or tag target clears
every pane it holds now.

Examples:
phux seen @4
phux seen work

Usage: phux seen [--json] <TARGET>

Arguments:
  <TARGET>  The pane, or the session, group or tag whose panes to clear.

Flags:
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux send-keys`

```text
Send keys to a pane.

tmux-shaped: each KEY is a named key (`Enter`, `Tab`, `Escape`, `Up`, `C-c`,
`M-x`, …) or a literal string. Literals normally type character by character; a
literal run immediately before `Enter` is delivered as a submission-safe paste
followed by the real key, honoring the pane's live bracketed-paste mode. TARGET
is resolved client-side to one pane, so the live pane is neither attached nor
resized.

Flags (`--json`, `--socket`) MUST precede TARGET: KEYS is a trailing var-arg, so
anything after TARGET is taken as a key to send.

`--json` prints how many input events the server acknowledged. A failure partway
carries `error.recovery`: part of the keys reached the pane, so read it before
sending again.

Examples:
phux send-keys demo "echo hi" Enter
phux send-keys work:1.0 C-c

Usage: phux send-keys [--json] <TARGET> <KEYS>…

Arguments:
  <TARGET>  Target selector: session, session:group, session:group.pane, @id, or
            `.` (focused). `=` is unsupported by headless commands.
  <KEYS>…   Keys to send: named keys and/or literal strings, in order.

Flags:
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux server`

```text
Run a server in the foreground

Binds a Unix domain socket, pre-seeds a session whose initial pane spawns the
user's `$SHELL` inside a real PTY, and serves `ATTACH` requests until Ctrl-C.

Usage: phux server [FLAGS] [SUBCOMMAND]

Commands:
  permissions  Show the macOS privacy grants the running server holds
  help         Print this message or the help of the given subcommand(s)

Flags:
      --ensure                    Ensure the selected local socket accepts, then
                                  exit without a TUI.

                                  Reuses a live coordinator or starts one with
                                  the same session-name template and
                                  spawn-on-attach policy as naked `phux`. Uses
                                  `--socket`, then `PHUX_SOCKET`, then the
                                  profile default (`PHUX_PROFILE`). Exits 0 only
                                  after a successful socket connection; startup
                                  or timeout failures exit 1 with a diagnostic
                                  on stderr. Startup is bounded to 10 seconds,
                                  including lock contention. Does not attach or
                                  create another session on an existing server.
      --json                      Emit stable, versioned JSON on stdout instead
                                  of the human view. On failure, stdout stays
                                  empty and stderr carries one JSON error
                                  object.
      --session <SESSION>         Name of the pre-seeded session. Matches what
                                  `phux attach <name>` will request.
                                  (default: default)
      --listen <HOST:PORT>        Also accept WebSocket clients on this
                                  `HOST:PORT` (the UDS stays on). Needs
                                  `[policy] mode = "paired"`, without which the
                                  server refuses to start: every connection then
                                  presents an enrolled client certificate over
                                  TLS, and a routable address (e.g.
                                  `0.0.0.0:8787`) also requires a `phux pair`
                                  token. Overrides `$PHUX_WS_ADDR`.
      --quic <HOST:PORT>          Also accept QUIC clients on this `HOST:PORT`
                                  (the UDS stays on). Needs `[policy] mode =
                                  "paired"`: every connection presents an
                                  enrolled client certificate. QUIC is always
                                  TLS 1.3-encrypted; a routable address also
                                  requires a `phux pair` token sent as the
                                  stream's opening preamble. Overrides
                                  `$PHUX_QUIC_ADDR`.
      --webtransport <HOST:PORT>  Also accept WebTransport (HTTP/3 over QUIC)
                                  clients on this `HOST:PORT` (the UDS stays on)
                                  — the browser's door to QUIC-class transport;
                                  the browser client dials it, falling back to
                                  WebSocket. Needs `[policy] mode = "paired"`,
                                  under which a session is admitted only through
                                  an end-to-end TLS session presenting an
                                  enrolled certificate, which a browser cannot
                                  open yet. Always TLS 1.3-encrypted; a routable
                                  address also requires a `phux pair` token
                                  carried in the CONNECT request
                                  (`Authorization: Bearer` from native
                                  consumers, `?token=<hex>` on the session URL
                                  from browsers). Overrides `$PHUX_WT_ADDR`.
      --connect <HOST:PORT>       Dial one relay outbound on `HOST:PORT`. If a
                                  matching `[[connector]]` entry exists, its
                                  token file and certificate pin are used;
                                  otherwise only a loopback endpoint is accepted
                                  for unauthenticated development. Needs
                                  `[policy] mode = "paired"`. Without this flag,
                                  every configured connector is supervised
                                  independently.
      --hub                       Run as a federation hub: consume the
                                  `[[satellites]]` registry from `config.toml`
                                  at startup, validating every enabled entry's
                                  endpoint (`quic://`, `ws://`, `wss://`, or
                                  `ssh://`) into the runtime satellite table,
                                  then dial and maintain one outbound link per
                                  satellite (QUIC and WebSocket links
                                  authenticate with a bearer token; `ssh://`
                                  bridges over `ssh HOST phux stdio-bridge`),
                                  relaying satellite-tagged frames over the
                                  links. A malformed enabled endpoint or a
                                  duplicate satellite name fails startup.
                                  Without this flag the registry is ignored.
      --exit-after-idle <SECS>    Exit once no client has been connected for
                                  SECS, even if panes are still running. For
                                  ephemeral servers: a test harness or CI job
                                  that bootstraps a private server per run and
                                  cannot guarantee its own cleanup step will
                                  execute. The clock starts at startup, so a
                                  server nobody ever connects to also exits.

                                  Without this flag the server keeps the
                                  multiplexer contract and lives until its last
                                  pane is gone.
      --autosave <PATH>           Deprecated: the server now keeps its sessions
                                  across a restart itself, and `phux restore`
                                  relaunches what a restart ended. The flag
                                  still works, as an export schedule: the server
                                  keeps the archive `phux archive export` writes
                                  at PATH, rewriting it atomically (temp file,
                                  fsync, rename) a few seconds after a change
                                  and at least once a minute. On a fresh start
                                  it imports the sessions PATH has and the
                                  server lacks, starting none of them, as `phux
                                  archive import` does. A development build
                                  refuses a production path.
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket to dial (default:
                                  `$PHUX_SOCKET`)
```

## `phux server permissions`

```text
Show the macOS privacy grants the running server holds

macOS charges every program in a pane to the server, so Full Disk Access, Screen
Recording and Accessibility are the server's to hold. Lists each as `granted`,
`denied` (or never asked), `not_determined` or `unknown` (always, off macOS),
plus the program macOS charges them to (`responsible_path`). Probing never
prompts. Asks over the local socket only; does not start a server. `--json`
prints `{"executable", "responsible_path", "bundle", "permissions": [{"service",
"status"}]}`.

Usage: phux server permissions [--json] [--open <SERVICE>]

Flags:
      --json            Emit stable, versioned JSON on stdout instead of the
                        human view. On failure, stdout stays empty and stderr
                        carries one JSON error object.
      --open <SERVICE>  Open SERVICE's pane in System Settings and print the
                        path to add there: the `phux Server` bundle through its
                        `Current` link, or the app macOS charges the server to.
                        Works without a server.
                        [possible values: full-disk-access, screen-recording,
                        accessibility]
  -h, --help            Print help

Global flags:
      --socket <PATH>   Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux service`

```text
Keep a server running across logout and reboot

Generates this host's native per-user service unit — a `launchd` `LaunchAgent`
on macOS, a systemd user unit on Linux — with the server's environment baked in,
so a rebooted host comes back with a server instead of waiting for someone to
log in and start one. A restarted server keeps its sessions, but every pane's
process died with the host: `phux restore` relaunches them.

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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux service install`

```text
Write the unit and hand it to the init system

Idempotent: rerunning reconciles an existing unit, so changing a listener
address is `install` again with the new flag.

Usage: phux service install [FLAGS]

Flags:
      --quic <HOST:PORT>    Accept QUIC clients on this `HOST:PORT`. A routable
                            address (e.g. `0.0.0.0:8788`) engages TLS and
                            requires a `phux pair` token. Prefer this over
                            `--listen` where UDP is open. A remote listener
                            needs `[policy] mode = "paired"`: with no mode set,
                            install writes it; `local` is refused.
      --listen <HOST:PORT>  Accept WebSocket clients on this `HOST:PORT`. The
                            fallback for networks that block UDP.
      --restore             Keep a session archive beside the server. The server
                            runs with `--autosave`, exporting the archive
                            atomically a few seconds after its sessions change,
                            and the unit exports once more on stop. The server
                            keeps its sessions across a restart either way;
                            after one, `phux restore` relaunches the processes
                            it ended.
      --hub                 Run the supervised server as a federation hub. The
                            service loads enabled `[[satellites]]` entries and
                            keeps their links connected across login, logout,
                            and reboot.
      --adopt               Never stop a running server to install. When one is
                            live, write the unit and arm it instead of loading
                            it, so the incumbent keeps its panes and the
                            supervisor takes over the next time a server starts.

                            Without this, an install over a live server is
                            refused, because loading the unit would supervise a
                            process that cannot bind the socket. With it,
                            nothing is stopped and nothing crash-loops. The
                            running process itself is never adopted: neither
                            launchd nor systemd can restart-supervise a process
                            it did not start.

                            A listener the unit names and the live server lacks
                            comes up by restarting that server in place, panes
                            kept (`phux upgrade`). If it cannot open, the config
                            and the unit are put back as they were.
      --print               Print the unit (and the restore wrapper) to stdout
                            without writing or loading anything.
  -h, --help                Print help

Global flags:
      --socket <PATH>       Server socket to dial (default: `$PHUX_SOCKET`)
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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux service prune-logs`

```text
Delete the accumulated per-pid `client-*.log` files

Usage: phux service prune-logs [--dry-run]

Flags:
      --dry-run        Report how many would be removed, and remove nothing.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux service reconcile`

```text
Bring an installed unit's restart policy up to date, in place

Rewrites only the keys that carry the restart policy and leaves every other byte
of the unit alone, so the listeners, hub mode and socket baked into it by an
earlier `install` are preserved rather than re-derived. Nothing is stopped and
no pane is lost.

On Linux `systemctl --user daemon-reload` picks the change up without touching
the running service. On macOS launchd cannot re-read a plist for a loaded job,
so the corrected policy takes effect at the next login or reboot; the command
says so rather than claiming otherwise.

Usage: phux service reconcile [--print]

Flags:
      --print          Print the reconciled unit to stdout without writing
                       anything.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux service status`

```text
Report whether a unit is installed and running

Usage: phux service status

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux service uninstall`

```text
Unload the unit and remove what `install` wrote

Usage: phux service uninstall

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --json           Emit the result as JSON on stdout.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux share changes`

```text
Follow changes after a sequence number

Usage: phux share changes [FLAGS] <NAME>

Arguments:
  <NAME>  Share name.

Flags:
      --after <AFTER>  Return rows with a sequence greater than this.
                       (default: 0)
      --wait <WAIT>    Seconds to wait for a row. At most 60. Zero returns what
                       is already there.
                       (default: 0)
      --limit <LIMIT>  Most rows to return. At most 1000.
                       (default: 100)
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
      --json           Emit the result as JSON on stdout.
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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
      --json           Emit the result as JSON on stdout.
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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
      --json           Emit the result as JSON on stdout.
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
      --socket <PATH>        Server socket to dial (default: `$PHUX_SOCKET`)
      --json                 Emit the result as JSON on stdout.
```

## `phux share grant`

```text
Mint a folder-scoped share grant

NAME is the share folder (1 to 64 of a-z, 0-9, and '-'). An optional /prefix is
a relative path inside it. The grant is a share credential, not a terminal scope
and not a satellite. It expires: the default is 1h and the longest is 12h.
`--no-expiry` is refused. Without `--ticket`, a certificate or CSR is read the
same way as `phux workload add-key`. `--ticket` prints a single-use enrollment
secret instead of reading a key.

Usage: phux share grant <FLAGS> <NAME[/PREFIX]>

Arguments:
  <NAME[/PREFIX]>  `NAME` or `NAME/prefix`.

Flags:
      --access <ACCESS>  `ro` or `rw`.
                         [possible values: ro, rw]
      --ttl <DURATION>   Lifetime. `Nh`, `Nm`, `Ns`, or a number of seconds.
                         Default 1h, maximum 12h.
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
      --socket <PATH>    Server socket to dial (default: `$PHUX_SOCKET`)
      --json             Emit the result as JSON on stdout.
```

## `phux share grants`

```text
List share grants

Usage: phux share grants

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
      --json           Emit the result as JSON on stdout.
```

## `phux share grep`

```text
Search files in a share

Usage: phux share grep [FLAGS] <NAME> <PATTERN>

Arguments:
  <NAME>     Share name.
  <PATTERN>  Pattern. A regex unless `--fixed`.

Flags:
      --prefix <PREFIX>           Directory or file inside the share. Empty
                                  searches the top.
                                  (default: )
      --fixed                     Match the pattern as text, not as a regex.
      --context <CONTEXT>         Lines to keep before and after a match.
                                  (default: 0)
      --max-matches <MAX_MATCHES>  Most matching lines to return. The server
                                  also stops at 10000 and at 1 MiB of match
                                  text.
      --all                       Search files larger than 8 MiB.
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket to dial (default:
                                  `$PHUX_SOCKET`)
      --json                      Emit the result as JSON on stdout.
```

## `phux share ls`

```text
List one directory in a share

Usage: phux share ls [--prefix <PREFIX>] <NAME>

Arguments:
  <NAME>  Share name.

Flags:
      --prefix <PREFIX>  Directory inside the share. Empty lists the top.
                         (default: )
  -h, --help             Print help

Global flags:
      --socket <PATH>    Server socket to dial (default: `$PHUX_SOCKET`)
      --json             Emit the result as JSON on stdout.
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
      --socket <PATH>        Server socket to dial (default: `$PHUX_SOCKET`)
      --json                 Emit the result as JSON on stdout.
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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
      --json           Emit the result as JSON on stdout.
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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
      --json           Emit the result as JSON on stdout.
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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
      --json           Emit the result as JSON on stdout.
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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
      --json           Emit the result as JSON on stdout.
```

## `phux share revoke`

```text
Revoke a share grant

Refuses a terminal or satellite credential; those stay on `phux workload
revoke`. A `t-...` id withdraws an unspent share ticket.

Usage: phux share revoke <CREDENTIAL_ID>

Arguments:
  <CREDENTIAL_ID>  `sha256:...` from `phux share grants`, or an unspent share
                   ticket.

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
      --json           Emit the result as JSON on stdout.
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
      --socket <PATH>        Server socket to dial (default: `$PHUX_SOCKET`)
      --json                 Emit the result as JSON on stdout.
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
      --socket <PATH>             Server socket to dial (default:
                                  `$PHUX_SOCKET`)
      --json                      Emit the result as JSON on stdout.
```

## `phux signal`

```text
Signal a pane's process group.

Delivers a POSIX signal to the program running in the resolved pane and every
subprocess it spawned — distinct from `phux kill`, which destroys the pane.
`freeze` (SIGSTOP) pauses the process mid-step; `resume` (SIGCONT) lets it run
again — the reversible brake for an agent about to do something rash. TARGET is
a selector.

Examples:
phux signal build freeze
phux signal . kill

Usage: phux signal [FLAGS] <TARGET> <SIGNAL>

Arguments:
  <TARGET>  Target selector (resolves to one pane).
  <SIGNAL>  Which signal to deliver.
            [possible values: interrupt, freeze, resume, terminate, kill]

Flags:
      --idempotency-key <HEX32>  Make the signal safe to retry: a repeat with
                                 the same key (32 hex digits) answers the first
                                 signal's result and delivers nothing. The
                                 server must advertise `keyed_signal`.
      --yes                      Deliver `interrupt`, `terminate`, or `kill`
                                 without asking.

                                 Without it those three ask on a terminal, and
                                 when stdin is not one they refuse with exit 2
                                 having sent nothing. `freeze` and `resume`, the
                                 reversible brake, never ask.
      --json                     Emit stable, versioned JSON on stdout instead
                                 of the human view. On failure, stdout stays
                                 empty and stderr carries one JSON error object.
  -h, --help                     Print help

Global flags:
      --socket <PATH>            Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux skill`

```text
Print the agent skill this binary ships with, on stdout.

The text is compiled into the executable, so it describes the verbs and flags
THIS build actually has — it cannot drift from the binary the way a copied file
can. It contacts no server and reads no config.

Give it to any agent that needs to drive phux: it teaches the read-act-wait
loop, the selector grammar, the difference between a level read and an observed
transition, the exit codes, and the safety rules for driving a terminal a human
may also be using.

Scopes are `quick` (core loop and safety), `agent` (lifecycle and identity),
`terminal` (screen and input mechanics), and `full` (everything, the default).
Examples:
phux skill
phux skill agent
phux --skill=terminal
phux --skill=quick | pbcopy

`phux skill setup` installs a small `phux` skill in each installed agent's skill
directory that points the agent here, plus a Claude Code session hook; `status`
reports it and `remove` takes it out.

Usage: phux skill [SCOPE] [SUBCOMMAND]

Commands:
  remove  Remove the skill stubs and hook `phux skill setup` installed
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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux skill remove`

```text
Remove the skill stubs and hook `phux skill setup` installed

Only files carrying phux's stub marker and the hook phux added are removed; any
other skill is left alone.

Usage: phux skill remove [FLAGS]

Flags:
      --agent <AGENT>  Only this agent (repeatable). Default: all four.
                       [possible values: claude, codex, opencode, pi]
      --project        Remove from this repository instead of the home
                       directory.
      --dry-run        Report what would change and change nothing.
      --json           Print the per-agent result as JSON
                       (`phux.skill-setup/v1`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux skill setup`

```text
Teach every installed agent about phux

Writes a stub skill named `phux` into each detected agent's user skill
directory: `~/.claude/skills` for Claude Code, and the shared `~/.agents/skills`
(written once) for Codex, `OpenCode` and pi. With no agent detected, only
`~/.agents/skills` is written. The stub tells the agent to run `phux skill`, so
the guide it reads always matches the installed binary. For Claude Code it also
merges one `SessionStart` hook into `~/.claude/settings.json` that tells each
new session whether it runs inside a phux pane; the hook is skipped when the
`install-claude` shim or the phux Claude Code plugin already registers phux
hooks. A `phux` skill phux did not install is left alone and reported as a
conflict; a `using-phux` skill (from `npx skills add no-phux/skills`) is
reported as present. Running it again updates a stale stub and reports the rest
as up to date.

Usage: phux skill setup [FLAGS]

Flags:
      --agent <AGENT>  Only this agent (repeatable). Default: every detected
                       agent.
                       [possible values: claude, codex, opencode, pi]
      --project        Install into this repository (`.claude/skills`,
                       `.agents/skills`, `.claude/settings.json`) instead of the
                       home directory.
      --dry-run        Report what would change and change nothing.
      --force          Write the stub over a `phux` skill phux did not install,
                       or beside a `using-phux` one.
      --json           Print the per-agent result as JSON
                       (`phux.skill-setup/v1`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --json           Print the per-agent result as JSON
                       (`phux.skill-setup/v1`).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux slot`

```text
Keep several panes in one layout slot, as tabs

A slot shows one of its tabs and keeps the others running at its size, so
switching never reflows. Attached clients switch what they show with their own
keys; `next` and `prev` here move the slot's default, what a fresh attach and
older clients show.

Usage: phux slot <SUBCOMMAND>

Commands:
  add   Make PANE the last tab of the slot showing TO
  next  Make the next tab the slot's default
  out   Give the tab PANE a slot of its own, split beside the one it left
  prev  Make the previous tab the slot's default
  help  Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux slot add`

```text
Make PANE the last tab of the slot showing TO

PANE leaves wherever it was: its own split collapses, or it leaves another slot.

Usage: phux slot add --to <PANE> [--json] <PANE>

Arguments:
  <PANE>  The pane to make a tab.

Flags:
      --to <PANE>      Any tab of the slot it joins.
      --json           Emit a schema-versioned JSON result or error.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux slot next`

```text
Make the next tab the slot's default

Usage: phux slot next [--json] [PANE]

Arguments:
  [PANE]  Any tab of the slot; `.` for the focused pane.
          (default: .)

Flags:
      --json           Emit a schema-versioned JSON result or error.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux slot out`

```text
Give the tab PANE a slot of its own, split beside the one it left

Usage: phux slot out [FLAGS] <PANE>

Arguments:
  <PANE>  The tab to take out.

Flags:
      --split <SPLIT>  Split axis: `horizontal` stacks the panes, `vertical`
                       places them side by side.
                       [possible values: horizontal, h, vertical, v]
                       (default: vertical)
      --ratio <RATIO>  Fraction left to the slot; strictly between 0 and 1.
                       (default: 0.5)
      --json           Emit a schema-versioned JSON result or error.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux slot prev`

```text
Make the previous tab the slot's default

Usage: phux slot prev [--json] [PANE]

Arguments:
  [PANE]  Any tab of the slot; `.` for the focused pane.
          (default: .)

Flags:
      --json           Emit a schema-versioned JSON result or error.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux snapshot`

```text
Read a pane's screen as text or JSON

The agent "floor": read what's on screen as JSON (`--json`) or a boxed text
view, without a TTY or tmux. The read is side-effect-free — the server walks its
own grid, so this neither attaches nor resizes the pane, and is safe to poll
against a pane another client is using.

TARGET is a selector (see the top-level help); omit it for the
most-recently-focused session.

A TARGET that names a document resource by `@N` or `^key` is read by its kind:
an accessibility tree prints its JSON, as `phux agent tree snapshot` does; a
typed document prints its content when it is text, and otherwise its size and
type; a pixel surface needs `--out FILE`. A document read attaches as an
observer while it reads. The screen flags apply to a terminal only.

Usage: phux snapshot [FLAGS] [TARGET]

Arguments:
  [TARGET]  Target selector. Omit for the most-recently-focused session.

Flags:
      --json            Emit stable, versioned JSON on stdout instead of the
                        human view. On failure, stdout stays empty and stderr
                        carries one JSON error object.
      --scrollback [N]  Include scrollback history above the viewport. Bare
                        `--scrollback` requests all retained history;
                        `--scrollback N` requests the most-recent N rows.
                        History appears in the JSON `scrollback` field; the
                        boxed view shows it above the viewport.
      --cells           Include per-cell OSC-133 semantic marks + styles.
                        Populates the JSON `cells` array (sparse: only cells
                        with a non-default style or a semantic mark). No effect
                        on the boxed view, which is plain text.
      --tail [N]        Return the last N rendered rows (history above the
                        viewport, then the viewport). Bare `--tail` returns 80;
                        `--tail 0` returns all, capped at 10000. The viewport is
                        a floor — a grid is never returned in part — and
                        `truncated` reports any dropped rows. With `--format`,
                        this instead bounds how far back the rendered capture
                        reaches (same wire request as `--scrollback N`); the
                        server applies the same 10000-row cap regardless.
      --unwrap          Join soft-wrapped rows into logical lines (rows as
                        written, not as painted). Cannot be combined with
                        `--cells`: cell coordinates are grid coordinates and do
                        not survive the join. With `--format`, this instead asks
                        the SERVER's Formatter to join soft-wrapped rows in the
                        rendered capture.
      --rendered        Emit the CLIENT's composited multi-pane view — the
                        assembled frame (layout tiling + dividers + status bar)
                        as the human's glass shows it — as dense structured
                        cells. Unlike the default side-effect-free read this
                        ATTACHES (drives the headless client render path),
                        though without a window-size vote, so the session's
                        panes keep their size. Mutually exclusive with `--cells`
                        / `--scrollback` / `--tail` / `--unwrap`; sizes the
                        composite via `--cols` / `--rows`.
      --format <FMT>    Render through the SERVER's libghostty-vt Formatter
                        instead of the lines/cells JSON: `html` for
                        inline-styled markup, `vt` for re-playable VT escape
                        sequences. Text output writes the capture verbatim to
                        stdout (HTML as UTF-8, VT as its raw decoded byte
                        stream); `--json` instead emits the whole `ScreenState`
                        document with the `rendered` field populated. Mutually
                        exclusive with `--cells` and `--rendered`.
                        [possible values: html, vt]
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
      --socket <PATH>   Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux spawn`

```text
Create a pane without attaching

With `--target`, the server creates and places the pane atomically beside a
split leaf in the shared arrangement; otherwise it joins the server's most
recently active session. The new pane's id prints to stdout. With `--satellite
NAME` on a federation hub (`phux server --hub`), the spawn is routed over the
hub's link to that satellite and the returned id is qualified with that host —
addressable through the hub by every satellite-capable verb. Does not auto-start
a server.

Usage: phux spawn [FLAGS] [COMMAND]…

Arguments:
  [COMMAND]…  Command (and arguments) to run instead of the default shell. Must
              follow `--`: `phux spawn -- htop`.

Flags:
      --satellite <NAME>         Route the spawn to a configured federation
                                 satellite (a name from `phux host ls --role
                                 satellite`, on a server running `--hub`).
      --target <TARGET>          Existing local pane beside which to place the
                                 new pane.
      --split <SPLIT>            Placement axis: `horizontal` stacks the panes,
                                 `vertical` places them side-by-side (requires
                                 `--target`).
                                 [possible values: horizontal, h, vertical, v]
                                 (default: horizontal)
      --ratio <RATIO>            Fraction of the split retained by TARGET
                                 (requires `--target`).
                                 (default: 0.5)
      --projection <KEY>         Legacy option; placed spawn refuses named
                                 projections.
  -c, --cwd <CWD>                Working directory for the new pane.
      --retain [SECS]            Keep the pane inspectable after its process
                                 exits, for SECS seconds (bare `--retain`: the
                                 server's default). Its screen, history, and
                                 exit status stay readable through `phux
                                 resource show` and `phux resource wait` until
                                 then, or until `phux kill`. Unplaced spawn
                                 only. Write `--retain=SECS` when a command
                                 follows.
      --idempotency-key <HEX32>  Make the spawn safe to retry: a repeat with the
                                 same key (32 hex digits) and the same request
                                 answers the first pane instead of spawning
                                 another. Draw one key per spawn. For a placed
                                 spawn with an unknown reply, use `phux terminal
                                 operation` to check its receipt without
                                 resolving the selector again.
      --parent <PANE>            The pane the new one is a child of, folded
                                 under it in lists; `none` for no parent.
                                 Default: the pane this runs in. Without
                                 `--target`, the new pane joins its parent's
                                 session and starts in its directory.
      --app <NAME>               Run an application in the new pane instead of a
                                 command: launched, mirrored into documents
                                 under the pane, and quit when the pane is
                                 killed (`phux agent app run NAME`). A macOS app
                                 name, a Linux command or `.desktop` id, or with
                                 `--browser` the browser.
      --browser [URL]            With `--app`, launch that browser on URL
                                 (default `about:blank`) with a fresh profile
                                 and mirror the page.
      --headless                 With `--browser`, run it with no window on
                                 screen.
      --json                     Emit stable, versioned JSON on stdout instead
                                 of the human view. On failure, stdout stays
                                 empty and stderr carries one JSON error object.
  -h, --help                     Print help

Global flags:
      --socket <PATH>            Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux status`

```text
Report the running server: pid, uptime, clients

One glance at the server behind the socket: whether it is running and as which
pid, since when, the protocol version it speaks, how many clients are attached,
the sessions it holds, and where its logs live. Does not start a server: with no
server running it reports as much and exits non-zero. Pass `--json` for the
stable, versioned machine shape instead of the human text; with no server that
shape is `{"running": false, ...}` on stdout, still exiting non-zero.

Usage: phux status [--json]

Flags:
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux swap-pane`

```text
Swap two panes in a layout

Both selectors must each resolve to exactly one local pane. Split geometry is
preserved and attached clients retain their local focus.

Usage: phux swap-pane [--projection <KEY>] [--json] <FIRST> <SECOND>

Arguments:
  <FIRST>   First pane selector.
  <SECOND>  Second pane selector.

Flags:
      --projection <KEY>  Named projection to edit instead of the shared
                          default; at most one may be given.
      --json              Emit a schema-versioned JSON result or error.
  -h, --help              Print help

Global flags:
      --socket <PATH>     Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux tag`

```text
Read and write pane tags (address them with #tag)

Tags are freeform strings attached to panes. Once a pane is tagged, the `#tag`
selector addresses every pane carrying that tag — e.g. `phux kill #build`, `phux
snapshot #web`.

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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux tag add`

```text
Add one or more tags to each pane a selector resolves to

Usage: phux tag add [--json] <TARGET> <TAGS>…

Arguments:
  <TARGET>  Target selector.
  <TAGS>…   Tags to add (the leading `#` is optional).

Flags:
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux tag ls`

```text
List the tags on each pane a selector resolves to

Usage: phux tag ls [--json] <TARGET>

Arguments:
  <TARGET>  Target selector (session, `session:group`, `@id`, `.`, `#tag`).

Flags:
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux tag rm`

```text
Remove one or more tags from each pane a selector resolves to

Usage: phux tag rm [--json] <TARGET> <TAGS>…

Arguments:
  <TARGET>  Target selector.
  <TAGS>…   Tags to remove (the leading `#` is optional).

Flags:
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux take`

```text
Take exclusive input control of a pane

Seizes exclusive input authority over the resolved pane: while held, only this
connection's input reaches the PTY — every other client's keystrokes (and any
agent's `send-keys`) are locked out. Use it to grab control of a pane an agent
is driving. TARGET is a selector (see the top-level help).

The lease belongs to this command's connection, so it ends when the command
exits. To keep the wheel, use `phux attach --take` or the `take-input` key.

Usage: phux take [--ttl <SECS>] [--json] <TARGET>

Arguments:
  <TARGET>  Target selector (resolves to one pane).

Flags:
      --ttl <SECS>     Have the server release the lease after this many
                       seconds, if this command's connection has not ended
                       first. It never extends the lease past the command's
                       exit. The wire's `ttl_ms` is a `u32`, so this caps at
                       4294967 (about 49.7 days).
      --json           Emit stable, versioned JSON on stdout instead of the
                       human view. On failure, stdout stays empty and stderr
                       carries one JSON error object.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux terminal`

```text
Create and place terminals; inspect creation receipts

Always returns versioned JSON. Creation commits membership, placement and launch
intent together; a receipt is not process or task completion.

Usage: phux terminal <SUBCOMMAND>

Commands:
  create     Create, place, and start a terminal from one strict JSON intention
  operation  Recover a retained creation receipt without executing or retrying
             anything
  run        Start argv directly in a new terminal and wait for that exact
             execution
  help       Print this message or the help of the given subcommand(s)

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux terminal create`

```text
Create, place, and start a terminal from one strict JSON intention

Use `api describe terminal.create` for the complete nested request schema. Argv
runs in a new process, never by typing into an existing shell. The resource and
failed/completed execution remain until explicit removal.

Usage: phux terminal create --request-json <JSON>

Flags:
      --request-json <JSON>  JSON intention containing `idempotency_key`,
                             session and optional argv/cwd/env/name/placement.
  -h, --help                 Print help

Global flags:
      --socket <PATH>        Server socket to dial (default: `$PHUX_SOCKET`)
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
      --socket <PATH>            Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux terminal run`

```text
Direct argv execution with no shell input or focus selection.

Waits by default. Prints a JSON result, then returns the child's exit status
(128 plus signal if signaled). The JSON result distinguishes a child exit from a
phux timeout, failed launch, or unknown outcome.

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
      --timeout <SECS>           Bound the wait after the creation receipt
                                 (1..=3600 seconds).
                                 (default: 600)
      --idempotency-key <HEX32>  Caller-generated operation key, or one
                                 generated and returned by phux.
  -h, --help                     Print help

Global flags:
      --socket <PATH>            Server socket to dial (default: `$PHUX_SOCKET`)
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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux theme install`

```text
Install a theme from a git URL or a local directory

SOURCE is cloned with the system `git` (or copied) into the managed theme
directory (`$XDG_DATA_HOME/phux/themes`, else `~/.local/share/phux/themes`)
under a name derived from the URL as Omarchy derives it: the last path segment
minus `.git`, an `omarchy-` or `phux-` prefix, and a `-theme` suffix. It must
hold `colors.toml` at its root. A local file is read as a Ghostty theme and
converted. Installing the same name again replaces it. Nothing in a theme is
executed.

Usage: phux theme install [--json] <SOURCE>

Arguments:
  <SOURCE>  Git URL, local theme directory, or Ghostty theme file.

Flags:
      --json           Emit a stable JSON document instead of human text.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux theme list`

```text
List installed and plugin-provided themes; `*` marks the selected one

Usage: phux theme list [--json]

Flags:
      --json           Emit a stable JSON document instead of human text.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux theme remove`

```text
Remove an installed theme by name

A plugin-provided theme is refused here: disable the plugin instead.

Usage: phux theme remove <NAME>

Arguments:
  <NAME>  Catalog name.

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux theme set`

```text
Select a theme: write `[theme] name` (or `file`) and signal a reload

With NAME, the catalog entry must exist and load. With `--file`, any
`colors.toml` path is accepted (`~/` expands), so pointing it at
`~/.local/state/omarchy/current/theme/colors.toml` follows the Omarchy theme
switcher. The other key is removed so exactly one selects. Explicit `[theme]`
slot keys keep overriding the selected theme.

Usage: phux theme set [--file <PATH>] [NAME]

Arguments:
  [NAME]  Catalog name (see `phux theme list`).

Flags:
      --file <PATH>    A `colors.toml` to follow instead of a catalog name.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux theme show`

```text
Show a theme's resolved colours, or the selected theme's when NAME is omitted

Prints the mode, every semantic colour after Omarchy's fallback cascade, the
shared palette-0..15 mapping, and the foreground-on- background contrast ratio.
A client that does not read plugin manifests uses `--json` here to resolve a
name.

Usage: phux theme show [--json] [NAME]

Arguments:
  [NAME]  Catalog name. Omit for the theme `config.toml` selects.

Flags:
      --json           Emit a stable JSON document instead of human text.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux unlock`

```text
Unlock a tab so it can be closed again

`TAB` is `SESSION:N` (0-based) or `SESSION:NAME`, as for `phux lock`.

Usage: phux unlock [--json] [--remote <[USER@]HOST[:PORT]>] <TAB>

Arguments:
  <TAB>  The tab: `SESSION:N` or `SESSION:NAME`.

Flags:
      --json                      Emit stable, versioned JSON on stdout instead
                                  of the human view. On failure, stdout stays
                                  empty and stderr carries one JSON error
                                  object.
      --remote <[USER@]HOST[:PORT]>  Run against the phux server on another
                                  machine instead of the local socket,
                                  ssh-style: `--remote me@mini`. Same target
                                  and resolution as `phux attach --remote`: a
                                  registered host is dialed directly over
                                  QUIC or WSS, and an unregistered one is
                                  paired over your ssh trust first and
                                  remembered (except `ls`, `version`,
                                  `whoami`, `doctor`, `upload`, `download`,
                                  and calls with `--json`: these never pair
                                  and refuse unregistered hosts, naming
                                  remedies). PORT defaults to 8788. Cannot
                                  combine with `--socket`.
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket to dial (default:
                                  `$PHUX_SOCKET`)
```

## `phux update`

```text
Update phux to the latest stable or next release, keeping sessions alive.

Checks the published release, downloads the archive for this platform, verifies
it against the checksum published beside it, replaces the binaries atomically,
and asks a running server to re-exec so live panes survive. `--channel next`
follows green `main` instead of the latest `vX.Y.Z`; `--channel latest` is the
numbered releases. `phux channel` is the same switch without the flag. A server,
its local clients, its satellites, and its relays must all run the same release,
so this is the command that moves a whole deployment in one step.

phux updates only installs it maintains: a release archive unpacked into
$PHUX_INSTALL_DIR, ~/.local/bin, ~/bin, /usr/local/bin, or /opt/phux/bin. A
Homebrew, Cargo, or Nix install is never modified — the exact native command is
printed instead — and an unrecognized location is refused rather than
overwritten.

The previous binaries are kept beside the new ones; `--rollback` puts them back.

Examples:
phux update --check
phux update --check --json
phux update
phux update --channel next
phux update --channel latest
phux update --dry-run --version v1.2.3
phux update --rollback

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
                              omit this when following `--channel next`.
      --channel <CHANNEL>     Release channel to follow. `stable` (also
                              `latest`) is the default (`vX.Y.Z`). `next` tracks
                              green `main` via the moving prerelease. `lts`
                              follows the promoted long-term-support release.
                              [possible values: stable, next, lts]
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
      --json                  Emit the stable, versioned JSON document on stdout
                              instead of the human view. On failure, stdout
                              stays empty and stderr carries one JSON error
                              object.
  -h, --help                  Print help

Global flags:
      --socket <PATH>         Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux upgrade`

```text
Hot-swap the running server to the installed binary

Asks the server to snapshot every pane, re-exec the on-disk binary, and re-adopt
the live PTYs, so the shells / editors / agents in every session survive a
binary update (e.g. after `cargo install` / `brew upgrade`). Clients briefly
disconnect and reconnect. This is the low-level primitive: it re-execs whatever
is already on disk and downloads nothing. `phux update` is the command that puts
a new binary there first.

A refusal the server marks as a passing race (its tree changed, a pane is still
being reaped, the handoff deadline elapsed) is retried a few times over about
five seconds. A server older than agent-session-safe handoff refuses while any
agent session exists; on a terminal this offers to close them and retry,
otherwise it prints the commands.

Usage: phux upgrade [--close-agent-sessions]

Flags:
      --close-agent-sessions  When an older server refuses because agent
                              sessions exist, close them (`phux agent session
                              close`) and retry without asking. Panes and agent
                              processes keep running; only the closed sessions'
                              event logs end.
  -h, --help                  Print help

Global flags:
      --socket <PATH>         Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux upload`

```text
Upload a file from this client's filesystem, not the pane cwd.

Returns the authoritative path on the terminal-owning host (including
satellites). Does not attach, resize, paste, or submit input. A wire path does
not imply that an agent provider understands video or other media.

Upload dials configured remote transports headlessly; it never pairs over SSH.
The timeout covers resolution, reading, and upload. Completed prints the path;
--json prints the receipt for completed, refused, or unknown outcomes. Refused
and unknown exit nonzero: do not blindly retry.

Usage: phux upload [FLAGS] <TARGET> <FILE>

Arguments:
  <TARGET>  Target selector: session, session:group.pane, @id, or `.`.
  <FILE>    File on this client's filesystem.

Flags:
      --extension <EXTENSION>     Override the inferred extension (1–16 ASCII
                                  alphanumeric characters).
      --timeout <SECS>            Overall deadline in seconds, bounded to
                                  1..=3600.
                                  (default: 60)
      --json                      Print the structured receipt on stdout,
                                  including non-success outcomes.
      --remote <[USER@]HOST[:PORT]>  Run against the phux server on another
                                  machine instead of the local socket,
                                  ssh-style: `--remote me@mini`. Same target
                                  and resolution as `phux attach --remote`: a
                                  registered host is dialed directly over
                                  QUIC or WSS, and an unregistered one is
                                  paired over your ssh trust first and
                                  remembered (except `ls`, `version`,
                                  `whoami`, `doctor`, `upload`, `download`,
                                  and calls with `--json`: these never pair
                                  and refuse unregistered hosts, naming
                                  remedies). PORT defaults to 8788. Cannot
                                  combine with `--socket`.
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket to dial (default:
                                  `$PHUX_SOCKET`)
```

## `phux version`

```text
Show this client's and the server's versions

Prints the package and protocol versions of this `phux` and of the server it
reaches, one field per line, for a bug report. With `--remote HOST` the server
is that host's. Without a server it prints the client's lines, then why the
server is unreachable (exit 1). Does not start a server.

Usage: phux version [--json] [--remote <[USER@]HOST[:PORT]>]

Flags:
      --json                      Emit stable, versioned JSON on stdout instead
                                  of the human view. On failure, stdout stays
                                  empty and stderr carries one JSON error
                                  object.
      --remote <[USER@]HOST[:PORT]>  Run against the phux server on another
                                  machine instead of the local socket,
                                  ssh-style: `--remote me@mini`. Same target
                                  and resolution as `phux attach --remote`: a
                                  registered host is dialed directly over
                                  QUIC or WSS, and an unregistered one is
                                  paired over your ssh trust first and
                                  remembered (except `ls`, `version`,
                                  `whoami`, `doctor`, `upload`, `download`,
                                  and calls with `--json`: these never pair
                                  and refuse unregistered hosts, naming
                                  remedies). PORT defaults to 8788. Cannot
                                  combine with `--socket`.
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket to dial (default:
                                  `$PHUX_SOCKET`)
```

## `phux wait`

```text
Block until a pane meets a condition.

Polls the side-effect-free screen read — the poll floor of the event surface:
always works, no shell integration. Exits 0 when the condition is met, and 124
when `--timeout` expires first. The timeout is one budget for the whole wait —
connecting, target resolution, and every screen read — so a server that stops
answering still ends the wait on time. The first read always gets at least 2
seconds, so `--timeout 0` checks the condition once. TARGET is a selector (see
the top-level help); omit it for the most-recently-focused session.

Matching is against the lines as WRITTEN: rows the terminal soft-wrapped at its
right edge are joined first, so text that straddles a wrap is found rather than
silently never matching.

A TARGET that names an accessibility tree or a text document by `@N` or `^key`
waits on its text instead, as each document arrives: `--until` matches a
substring of the whole document, and `--regex` one line of it. `--tail`,
`--output-only` and `--idle` apply to a terminal only; a document wait needs
`--until` or `--regex`, and a binary document or a surface is refused (exit 2).
A document that closes before it matches exits 1.

Flags may come before or after TARGET; a bare `--tail` reads the next word as N,
so spell N out when TARGET follows it.

Examples:
phux wait --until "BUILD SUCCESSFUL" build
phux wait --regex "test result: (ok|FAILED)" --output-only build
phux wait --idle 750 repl

Usage: phux wait [FLAGS] [TARGET]

Arguments:
  [TARGET]  Target selector. Omit for the most-recently-focused session.

Flags:
      --until <TEXT>     Succeed once any line contains this substring. NOTE:
                         this matches ANY line, including the shell's echo of a
                         command you just typed — match on text that appears
                         only in OUTPUT, or pass `--output-only`.
      --regex <PATTERN>  Succeed once any line matches this Rust regular
                         expression. One line at a time, so `^` and `$` anchor
                         to a line you can see. An invalid pattern is a usage
                         error (exit 2) reported before the wait starts, never a
                         wait that quietly never matches.
      --tail [N]         Match only within the last N lines, and read that much
                         history to do it. Bare `--tail` uses 80; `--tail 0`
                         uses all retained history, capped at 10000. Without it,
                         only the viewport is read. N counts logical lines AFTER
                         wrapped rows are joined and ignores the blank rows
                         under the cursor, and unlike `snapshot --tail` the
                         viewport is not a floor: `--tail 3` really does mean
                         only the last three lines with content count —
                         including the prompt block already back on screen, so
                         leave room for it. A bare `--tail` reads the next word
                         as N, so spell N out when you also pass TARGET (`--tail
                         80 build`, not `--tail build`).
      --output-only      Ignore lines the shell marked as your own typed input,
                         so a wait cannot be satisfied by the echo of the
                         command that started the work. Needs a shell with
                         OSC-133 integration; with none, nothing is filtered and
                         phux says so on stderr rather than pretending.
      --idle <MS>        Succeed once the matched lines hold still for this many
                         milliseconds (the pane has settled). Default when
                         neither `--until` nor `--regex` is given. With `--tail
                         N`, only those lines have to hold still — a spinner
                         further up does not count.
      --timeout <SECS>   Give up after this many seconds (exit 124), counted
                         from the start of the command: connecting, resolving
                         TARGET, and every screen read share the one budget. The
                         first read always gets at least 2s, so 0 checks the
                         condition once. Default: wait forever.
      --json             Emit stable, versioned JSON on stdout instead of the
                         human view. On failure, stdout stays empty and stderr
                         carries one JSON error object.
  -h, --help             Print help

Global flags:
      --socket <PATH>    Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux watch`

```text
Stream a pane's live events (the push half of the agent surface).

Subscribes to the server's event stream and prints one event per line. The
subscription neither attaches nor resizes the pane — safe to watch a pane a
human or another agent is actively using. TARGET is a selector (see the
top-level help); omit it for the most-recently-focused session.

With no bounds the stream runs until EOF or Ctrl-C. `--until EVENT` makes it a
gate: the first matching event is printed and `watch` exits 0. `--timeout SECS`
gives up and exits 124, the same code `phux wait` uses. If the server closes the
stream before an `--until` event arrives, that is exit 1 — the event did not
happen and can no longer happen.

With `--json` each line is one JSON object and nothing else is written to
stdout: no per-line schema_version, and no summary line on timeout.

Examples:
phux watch build
phux watch --json work:1.0
phux watch --until asked --timeout 120 reviewer

Usage: phux watch [FLAGS] [TARGET]

Arguments:
  [TARGET]  Target selector. Omit for the most-recently-focused session.

Flags:
      --until <EVENT>   Exit 0 as soon as an event with this name arrives.
                        Repeatable; any one of them satisfies the watch. The
                        vocabulary is the one this stream prints: `agent_state`,
                        `asked`, `bell`, `command_finished`, `command_started`,
                        `controller_changed`, `cwd_changed`, `dirty`, `idle`,
                        `journal_gap`, `pane_closed`, `pane_spawned`,
                        `ports_changed`, `source_gap`, `terminal_control`,
                        `title_changed`, `unknown`. `unknown` also matches
                        `cwd_changed`, `terminal_control`, `journal_gap`, and
                        `source_gap`, which printed as `unknown` before they had
                        names, so an existing `--until unknown` keeps working.
                        An unrecognized name is a usage error (exit 2) reported
                        before the watch starts, never a watch that quietly
                        never matches.
      --timeout <SECS>  Give up after this many seconds (exit 124). Applies with
                        or without `--until`. Subscribing always gets at least 2
                        seconds, so `--timeout 0` subscribes once and still
                        reports the cursor. Default: stream until EOF or Ctrl-C.
      --after <CURSOR>  Resume from the cursor a previous run printed: events
                        the server still holds since then are replayed before
                        live ones. A cursor from another server run is ignored,
                        and said so. The cursor this run reached is the last
                        line on stderr.
      --json            Emit stable, versioned JSON on stdout instead of the
                        human view. On failure, stdout stays empty and stderr
                        carries one JSON error object.
  -h, --help            Print help

Global flags:
      --socket <PATH>   Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux whoami`

```text
Report who this connection is to the server

Prints the principal and credential id (for a paired device), the auth route
(the local socket, or a QUIC / WebSocket bearer credential), the peer uid (local
socket), the OS user and host the server runs as, and the server's version, one
field per line. Read only: a phux server never switches users, so the serving
user is also the user every pane runs as. With `--remote HOST` it reports what
that dial authenticated as there. Does not start a server.

Usage: phux whoami [--json] [--remote <[USER@]HOST[:PORT]>]

Flags:
      --json                      Emit stable, versioned JSON on stdout instead
                                  of the human view. On failure, stdout stays
                                  empty and stderr carries one JSON error
                                  object.
      --remote <[USER@]HOST[:PORT]>  Run against the phux server on another
                                  machine instead of the local socket,
                                  ssh-style: `--remote me@mini`. Same target
                                  and resolution as `phux attach --remote`: a
                                  registered host is dialed directly over
                                  QUIC or WSS, and an unregistered one is
                                  paired over your ssh trust first and
                                  remembered (except `ls`, `version`,
                                  `whoami`, `doctor`, `upload`, `download`,
                                  and calls with `--json`: these never pair
                                  and refuse unregistered hosts, naming
                                  remedies). PORT defaults to 8788. Cannot
                                  combine with `--socket`.
  -h, --help                      Print help

Global flags:
      --socket <PATH>             Server socket to dial (default:
                                  `$PHUX_SOCKET`)
```

## `phux workload`

```text
Manage the mTLS workload authority

The workload CA and the registry of client credentials it admits over mutual
TLS. `authority` prints the CA fingerprint (`--init` creates the CA); `add-key`
enrolls a client certificate or signs a CSR read from stdin or `--file`, never
from the command line; `list` and `revoke` show and retire credentials.
`repair-paired` explicitly restores the permissions missing from an old
full-control paired device. These write the state directory directly and never
contact a server; a running server applies each change on its next connection,
with no restart.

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
      --json           Emit the result as JSON on stdout.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
                                 --json` row; session and Terminal ids restart
                                 with the server, so group:ID and terminal:ID
                                 are refused), or a control class: page, window,
                                 display, alone or as CLASS:HOST, the only
                                 selectors besides resource:KEY that let input
                                 reach a mirrored page, window or display, or
                                 let observe watch a mirrored window or display.
                                 A human device enrolled with the full-control
                                 pairing ceiling also gets observe@display and
                                 observe@window. Repeatable; at least one is
                                 required.
      --expires-in <SECONDS>     Seconds until the credential expires (at most
                                 20 years).
                                 (default: 7776000)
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
      --socket <PATH>            Server socket to dial (default: `$PHUX_SOCKET`)
      --json                     Emit the result as JSON on stdout.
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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
      --json           Emit the result as JSON on stdout.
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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
      --json           Emit the result as JSON on stdout.
```

## `phux workload list`

```text
List enrolled credentials

Usage: phux workload list [--public-keys]

Flags:
      --public-keys    Also print each credential's public key (hex DER).
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
      --json           Emit the result as JSON on stdout.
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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
      --json           Emit the result as JSON on stdout.
```

## `phux workload revoke`

```text
Revoke a credential: new connections are refused and live ones end

A running server observes the registry write and closes every connection the
credential admitted; no restart is needed. `phux pair revoke` accepts the same
`sha256:` ids. A satellite's credential ends its link to this hub. A `t-...`
ticket id withdraws an enrollment code nobody has used yet.

Usage: phux workload revoke <CREDENTIAL_ID>

Arguments:
  <CREDENTIAL_ID>  Credential id (`sha256:...`) printed by `add-key` or `list`,
                   or an unspent enrollment ticket (`t-...`) printed by `phux
                   pair --enroll` or `phux host ticket`.

Flags:
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
      --json           Emit the result as JSON on stdout.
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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
      --json           Emit the result as JSON on stdout.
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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
      --json           Emit the result as JSON on stdout.
```

## `phux worktree`

```text
Manage git worktrees and their bound sessions

Each worktree binds to one session whose name is derived from the worktree's
directory basename. The derivation is a pure function of the path, so the
binding is computed on demand and can never go stale — phux stores no worktree
state and the server knows no git.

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
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --json           Emit a stable JSON document instead of human text.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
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
      --json            Emit a stable JSON document — branch, path, session, and
                        the seed pane's `terminal_id` — instead of human text.
                        This is the first call in a fan-out script, and the id
                        it returns is the pane the caller then sends its first
                        prompt to. Cannot combine with `--attach`: an attached
                        session owns stdout.
  -h, --help            Print help

Global flags:
      --socket <PATH>   Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux worktree open`

```text
Open the session bound to an existing worktree, creating it if absent

Idempotent: an already-live session is reported and left alone, so scripts and
keybindings can call this without checking first.

Usage: phux worktree open [FLAGS] <TARGET>

Arguments:
  <TARGET>  Worktree path, branch, or derived session name.

Flags:
      --repo <PATH>    Path inside the repository the worktree belongs to.
                       (default: .)
      --attach         Attach to the session instead of only reporting its name.
      --json           Emit the same document `worktree new --json` emits,
                       whether the session was created now or was already live —
                       so a script that re-enters a fleet gets the seed pane
                       without special-casing.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```

## `phux worktree remove`

```text
Remove a worktree, killing the session bound to it first

The session is killed before git runs, because git refuses to remove a worktree
whose files are held open and a shell sitting in that directory holds it open.
Refuses the worktree you are standing in.

Usage: phux worktree remove [FLAGS] <TARGET>

Arguments:
  <TARGET>  Worktree path, branch, or derived session name.

Flags:
      --force          Pass --force to git, removing a worktree with local
                       changes.
      --repo <PATH>    Path inside the repository the worktree belongs to.
                       (default: .)
      --json           Emit a stable JSON document instead of human text. A
                       fan-out teardown script has the same parsing problem
                       creation does.
  -h, --help           Print help

Global flags:
      --socket <PATH>  Server socket to dial (default: `$PHUX_SOCKET`)
```
