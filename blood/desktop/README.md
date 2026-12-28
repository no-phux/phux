# The desktop app

A window onto the panes of phux servers. Written in Blood, drawn with Blood's `ui`. It uses the connection,
protocol, sessions, splits and input rules of the terminal client in `blood/client`.

## Where things are

| Folder | What |
| --- | --- |
| `base/` | What everything knows: facts, asks, commands, keys, colours. No state. |
| `app/` | The state, the one way it changes, the windows, and `window.blood`, which shares a window out. |
| `line/` | One connection to one session. `app` coordinates it; `main` and `edge` drive its I/O. |
| `edge/` | Programs, files, clipboard, links. The only I/O beside `line` and `main`. |
| `drive/` | Reads the scripts that drive the app. |
| `pane` `splits` `list` `waiting` `finder` `make` `settings` `places` `changes` `pages` `plugins` | The areas. |
| `patches/` | Our changes to Blood's `ui`, applied by the build. |

A server on another computer is reached by `phux host-pipe`, a hidden command that the edge starts: it finds the way and
signs in, calls back on a socket of ours, says how it went in one line, and then passes bytes on.

After a fatal signal the same process, in a bundle of macOS a new one, starts the app again (`again.blood`,
`native/crash.c`), with its windows and what was typed in answers, and adds what it was to `crashes.txt` beside
`desktop.json`. A second one within 30 seconds ends it. A trap of Blood ends the app, since Blood does not tell the program;
the next start brings the same back.

What `ui`, `phux` or the protocol cannot do is in `GAPS.md`. Add to it instead of working around it.

Look in Blood first: `ui.terminal` draws, searches and selects, `ui.motion` moves, `md` and `diff` read. Ours stay: the
splits, since the server holds them for all clients, and the dialogs and buttons, since `ui.kit` has colours of its own
where ours follow the terminal's.

## An area

An area is a folder. It changes its own state, and nothing else. It sees `Facts` (`base/facts.blood`), which
the app works out from the connections, and says what it wants in `Out` (`base/out.blood`). It never
sees a connection. `app/areas.blood` routes messages to the areas. Implement the drawing entry
points the area uses. For example, `changes` and `pages` draw beside the panes and need no `over`.

| | |
| --- | --- |
| `State` | What only this area knows, such as what was typed. A fact that is in `Facts` is not kept again. |
| `Msg` | What its own drawing can say. |
| `commands()` | Its commands: a name, a title, keys, what it `needs`. |
| `command(...)` | Does one of them. Not called for one with `does`, which names an action of the shared client. |
| `update(...)` | Changes `State` for a `Msg`, or asks for something. |
| `heard(...)` | What became of an `Exec`, a `Load`, a `Watch` or an `After` that it asked for. |
| `over(...)` | Draws an overlay if the area opens one. |
| `draw(...)` | Draws its place in the window, if `app/window.blood` gives it one. |

Rules:

- Keep area-specific controls in their area. Put shared presentation rules in `base` when a second
  area needs them. For example, `base/display.blood` fits images and makes control characters visible.
- Keep preview reads separate from interactive terminal state. A thumbnail must never claim a
  terminal size, take focus, acknowledge unseen output or reveal password input.
- What a person can do is a command. A key, a menu row, a button and a row of the finder all say its name. Give
  `menu: true` to have it in the menu of a pane, and `given: "session"` when it needs an argument.
- Cmd-K (Ctrl-Shift-K on Linux) opens recent destinations. Return goes back to the last pane.
  Type to search destinations and commands together, or choose `>` for commands and `@` for places.
  To close another session without switching, type `close` and its name or right-click it in the list.
  The confirmation defaults to Cancel and checks the session identity again before closing.
- What is known of other computers is in `Facts.computers`. `stands` says how a computer is reached (`Here`, `Trying`, `Lost`,
  `Login`, `Refused`) and `why` in words; ask `Connect` to try again now, and `Computers` after changing the registry.
- To search every pane, ask `Search` with the text. `Facts.search` has the hits, newest first in each pane, and
  grows as the servers answer. An empty text or closing the finder ends it.
- To open something, ask for `Open` with your area's name and a word for `what`. The one on top has
  the keyboard; Escape and a click beside it close it. The node that takes its keys is
  called `keys`, and a line to type in is `base.TYPED`.
- A key goes to the pane that has the keyboard on screen: ask `Type`. When that pane is still coming, or away with its
  connection, `app/early.blood` keeps it for that pane alone, in order, and says so when it had to throw it away. A paste
  asks `Give`.
- Keys are in the `[keys]` of `desktop.toml`: `split-right = "ctrl-shift-d"`, several one after the other as `"ctrl-b v"`, a list for
  more than one way, and `"none"`. After the first of several the next one goes to `settings/keys.blood`, never to a pane.
- Focus moves only when the person asks for it: `Focus`, `Show`, `Visit`.
- The app starts a server for this computer once, when it finds none at its own start (`app/start.blood`). One that stops later
  is started only by the person, with `start-server`. A session that a returning server does not have yet is looked for
  again for ten seconds.
- What a pane is called is worked out in `app/names.blood` alone: program and folder, and for twins the folder above, or a
  number that stays while the pane lives.
- A session, a pane or a tab is named with its connection (`LineId`). What was meant for a
  connection that is gone does nothing.
- Drawing writes nothing and works nothing out that `update` or `Facts` could.
- Sizes, the room around things, corners and the looks of a row, a button, a field and a dialog are in `base/scale.blood`,
  `base/dialog.blood` and `base/button.blood`. Give no number of your own.
- What comes and goes has `desk.base.comes`, and what moves `desk.base.MOVES`. Motion shows where something came from,
  never holds back a key or what is ready, and never moves the text of a pane. A window at rest draws nothing.
  The highlight and the terminal cursor use shorter springs for key repeat. They follow the latest position,
  including a reversal mid-step. Cursor motion belongs to the view; the snapshot still tells the input method and
  screen reader where the cursor is. A new grid, a large jump or reduced motion puts it there immediately.
- Colours and the text size come from `f.look`. Text from a program is not to be trusted: show a link in
  full, and ask when it says another address than it opens.
- A field that takes the keyboard when it opens is named in `Over.keys`: `keys/box/name`.
- Feedback and Undo stay inside the bottom-right pane without resizing it (`app/cards.blood`, `desk.base.toast`).
  Connection notices stay beside a name (`Frame.aside`) where they fit. Longer notices and requests have their
  own cards beside Find or below the panes. An area gives the words and their height and draws with `desk.base.card`.
- Closing one pane takes effect immediately. `Shut` closes an idle pane. `Hide` keeps a busy job running
  in `Session.hidden`, where `Visit` brings it back. `app/moves.blood` remembers both actions and moves
  for `undo`. Ending a session or closing several tabs with running jobs still asks first.
- `changes` is drawn beside the panes (`Facts.dock`) and not over them. Its `Over` says only that it has the keyboard, so
  the keys of all commands go on working, and any of them gives the keyboard back to the panes.
- What Git says of a pane's checkout, and the text of a file, are asked with `Checkout`. The pane's own server answers, and
  nothing runs or is read here. `view-file` with `file` and `line` shows a file there.
- What programs publish (a page, a picture, a document) is in `Facts.shares`, and is sent only while a window shows it.
  `studio.blood` turns pictures into pixels beside the app, always the newest one. `pages` draws one in a tile, with a
  `Page` that is its own; `paper.Reader` in it is where the person reads, looks and marks.
  What a person does there goes through `pages.touch`. A format that nobody here knows is a tile with its name.
- `paper/` lays Markdown out as rows of cells. What it shows comes from agents and other computers: it fetches nothing,
  and `ask-link` with `url` puts a question before a link opens.
- To open a file at a line, run `edit-file` with `file`, `line` and `cwd`. The file is never read by a shell.
- A person must not see whether a split is the server's or this window's.

To add to an area, change only its folder. When it needs a fact or an ask that is not there, add it to `base/` and
`app/` in a commit of its own and push that first, since others build on those files. To add an area, copy
the folder `waiting` and add its lines to `app/areas.blood`.

## Appearance

Under **Settings → Appearance**, choose **Theme** for colors and **Interface style** for shapes and depth.
For example, `theme = "cyber-terminal"` works with both `interface-style = "classic"` (rounded, the default)
and `interface-style = "angular"` (square corners). `pane-material = "glass"` gives each pane a raised
surface with space around it. `"classic"` (the default) keeps the compact dividers. Either material works
with either corner style. On macOS, Glass also requests a frosted window backdrop.
`motion = "smooth"` (default) or `"snappy"` changes how quickly the interface settles. `motion-smoothing = "off"`
turns it off. An explicit `cursor-motion` keeps its own timing. The system's reduced motion preference still applies.
`cursor-laser = true` adds a trail when cursor motion is enabled. `cursor-laser-strength` sets its length
and persistence as a percentage from 50 to 150 (default 100). Adjust it under Terminal → Cursor.

Desktop and phone share [themes.json](../../crates/phux-design/tokens/src/themes.json) for colors, including
optional `accent`, `quiet` and `good` overrides. [finishes.json](../../crates/phux-design/tokens/src/finishes.json)
defines corner radii in points (`control`, `panel`, `pill`, `icon`) and `depth` from 0 (flat) to 1 (full relief).
Run `bun tools/main.ts design-gen` and `bun tools/main.ts design-gen --check` after editing either catalog.

Draw with `f.look` and `f.look.finish`. Keep hit areas, keyboard behavior and accessibility independent of style.

### Spacing and borders

Use points from `base/scale.blood` for both drawing and deciding how much fits.

- Use `TIGHT` (4) inside a group, including the inset around a selected settings row. Use `AROUND` (8) between
  groups, around list panels and at menu edges. Two adjacent Glass frames share one 8-point gutter.
- Align titles, field labels and notes to `PAD` (10) inside the list panel. A suggestion starts under the value
  it completes. Leave `SECTION` (12) between sections and `ASKS` (20) around a confirmation.
- Use `RULE` (1) with `look.edge` for a raised surface, `look.line` for interior boundaries and `look.accent`
  for the field or waiting card that receives the keyboard. Keep the border width stable across focus changes.
  Take radii from the finish, including inline code and checkboxes.
- Reserve `HINT_H` before fitting rows. Keep the primary action visible when space runs short. A status and its
  title share one row; give the title the remaining width. Keep the full accessible name.

Check `settings.desk` at 420×400, `sidebar.desk` and `new.desk` for alignment, `waiting.desk` for keyboard
actions, and `glass.desk` for nested splits. Check the compact sidebar at 159, 160 and 181 points in the list tests.

- Measure toolbar controls in points. `list.toolbar_width()` includes the waiting badge even when it is
  absent. `app/window.blood` uses that width and the native button bounds to decide where the row fits.
- Lay out the final terminal grid once. Use `base/reflow.blood` for the moving surface and clip the
  picture to it. Keep input at the destination throughout. Key motion by connection and pane so a
  reorder preserves identity. A split has a surviving sibling; selecting another tab may have none.
- Check the first, intermediate and settled frames. `app/reflow_tests.blood` measures the Glass
  surfaces; `pane/reveal_tests.blood` checks clipping, opacity and input while the split opens.

## Polish it live

```sh
bun tools/main.ts desk live                  # against a server and a home of its own, which end with it
bun tools/main.ts desk live --own            # against your own server, with your settings
```

This builds the app and opens it as `Phux Live` beside the installed one. Save a file in `blood/desktop` or
`blood/client`: the app is built and starts again with the same windows. When the build fails, the compiler says why
and the app stays. Quit the app, or press ctrl-c, to end it. The first time takes minutes: it fetches the pinned
compiler. `--socket PATH` is any other server. The server's phux is `PHUX`, else `target/debug/phux`, else the installed
one. The code is not optimized, so judge speed and long motion with `--release`, which builds slower.

To look at one state as a picture, write the way to it as a script and open what it wrote. A new script needs no more:

```sh
cat >blood/desktop/scripts/find-empty.desk <<'END'
focus
click Find
wait Commands
type nothing has this name
wait Nothing matches
shot find-empty.png
END
PHUX=$(command -v phux) bun tools/main.ts desk run --out /tmp/looks blood/desktop/scripts/find-empty.desk
```

The picture is in `/tmp/looks/find-empty`. A `wait` says what must be there, and fails without it. CI runs every
file in `scripts/`, on Linux and on a Mac, and keeps the pictures of each run. The steps are listed below.
Before you push: `desk check`, `desk test .` and the scripts of what you touched.
The release checks also run `scripts/packaged/*.desk` with the Blood channel CLI.
Just TUI needs the terminal client bundled with that CLI; a plain Cargo build omits it.

## Check and look

From the root of the repo. The first build takes some minutes, later ones seconds.

```sh
bun tools/main.ts desk check                 # types, all of it
bun tools/main.ts desk test .                # the tests of this package
bun tools/main.ts desk bench app/desk_bench_tests.blood   # what a window and a key cost; a frame at 120 Hz has 8.3 ms
bun tools/main.ts desk run SCRIPT...          # builds, and drives the app
bun tools/main.ts blood-lint [FILE...]       # Blood's linter; without FILE the client and the engine too
```

`bench_cursor_repeat` measures CPU work for a two-pane scene with an edit every fourth frame at a simulated
120 Hz. It excludes the socket, the GPU and the display. `pane/cursor_tests.blood` reads the painted cursor
and text from the frame; `app/motion_tests.blood` checks key repeats at 60, 120 and 144 Hz. For Metal submission
timings on a Mac, launch the app binary with `BLOOD_UI_METAL_TRACE=120`. Physical key-to-display latency needs
a measurement on the display itself.

`app/pace.blood` batches sustained output for 17 ms to keep frames from queuing. Typing wakes the connection.
Within 250 ms, the first output advancing the focused pane's sequence can draw immediately, even after the
server acknowledges the key. A program can print on its own, so this is a scheduling hint only. Deferred
text keeps the IDs of all windows showing it until a frame is due. A structural change redraws all windows.

Every finding of the linter fails, advice too, and so does an item without `pub` or `priv`. Lint a file before you
go on to the next one. `desk check` lints the files that differ from `origin/blooddesk/main`. CI lints all,
and looks for exports that nobody uses. Fix the cause.
`blood-lint.json` turns on the rules for names and allows nothing: `allow` is for a rule that is wrong for all of our
code, with the reason here. The findings from before the gate are counts in `blood/lint-known.json`. The command
lowers them; nobody raises them.

Tests are beside the code, in `*_tests.blood`: put facts and a message in, and look at the state and what was asked.

`desk page` uses a page of a real Chrome by a script (`scripts/page`), as a tile. `desk-page.yml` runs it, by hand or when that code changes.

`desk run` starts a phux server of its own for each script, with one session, `work`, and stops it afterwards.
It takes the phux of this tree, `target/debug/phux` (`cargo build -p phux`), or the one that `PHUX` names, and
never the one on `PATH`. A build from source has no terminal client: `BPHUX` names one, which `old-server` needs. `--jobs 8` runs eight scripts at a time. Several scripts write into
`blood/.work/desk/scripts/NAME`, or into `--out DIR`: a `log`, and their pictures.
In a `sh` step `$REPO` is this repo, and `$OLD_PHUX` the last released 1.x. A script that needs a command says so, `# needs COMMAND`, and is skipped when that phux lacks it. The last lines name
each script that was skipped or failed, with the reason, and count. In CI a skip fails, unless
`--may-skip NAME=REASON` is in the workflow.
`DESK_LATE=300` makes the machine slow: each `phux` starts so many milliseconds late, and the app hears the server so late.
Run a new script with it too. Red only then means one of two things. The app drops what a person asked while it still waited
for something: mend the app. Or the script goes on before the picture shows what it uses next: wait for that. A longer
wait mends neither. `old-server`, `said`, `second` and `stopped` are red with it for nothing, as they need the server
itself and not a way to it, and `older` is, as it has too much to fetch.
`--config FILE` is more for that server's config, and `NAME.toml` beside `NAME.desk` is taken by itself. Never start the app by hand without
`PHUX_SOCKET` set to such a server: it would attach to your own.

A script has one step a line. `#` starts a comment.

| Step | |
| --- | --- |
| `focus`, `blur` | The window gets or loses the focus. Begin with `focus`. |
| `type TEXT`, `key CHORD...` | `key ctrl-shift-d enter` |
| `compose TEXT` | What an input method has put together so far, in the pane with the keyboard. `compose` alone ends it. |
| `click X Y`, `right`, `middle`, `back`, `forward` | Or a name instead of a place: `click New Pane`. |
| `move X Y`, `drag X1 Y1 X2 Y2`, `scroll X Y DY` | In points. |
| `click cell ROW COLUMN` | Any place `X Y` in these steps may be a place in the pane that has the keyboard, counted from 1: `drag cell 3 5 cell 4 10`. Fonts differ, so use this inside a pane. |
| `hold X1 Y1 X2 Y2`, `drop X Y` | A drag that stops with the button down, and its end. |
| `shift STEP`, `alt STEP`, `ctrl STEP` | With that key down: `shift click 10 20`. |
| `held key CHORD` | The key again, as a key that stays down gives it. Comes after `key CHORD`. |
| `files X Y PATH, PATH` | Drops files there, as another app would. |
| `size W H` | |
| `motion` | From here on things move as they do for a person. Without it each picture shows the end. |
| `run COMMAND` | `run show-beside session=other` |
| `open ITEM` | The system opens the app with a folder, a file or a `phux://` link. |
| `sh COMMAND` | A shell command beside the app, such as `sh phux new -s other --json`. `wait ended 0` waits for it. A server that it starts at `$HOME/NAME/s` ends with the run. |
| `wait TEXT`, `gone TEXT` | In the names of the tree, the text of the panes, and what was copied or opened. 5 s at most. Not for what the line typed before it shows already: `type echo a$((1+1))` and `wait a2`. |
| `mac STEP`, `linux STEP` | Any step, on that system alone: `linux key ctrl-shift-k`, `mac key cmd-k`. A script presses the keys that a person on each system has. |
| `# only linux: WHY` | The script is left out on another system, in CI too. |
| `# needs COMMAND` | An older phux has no such command, so the script is left out with a word. |
| `# before SHELL COMMAND` | Runs before the app starts, such as to write a file that it reads then. |
| `# ssh agent` | The app runs with an ssh-agent that has one key, whose public half is `~/id.pub`. |
| `# keeps windows` | The app has a file of windows, `$DESK_STATE`. `sh` can start a second one on it as `$DESK`. |
| `repeat N`, `end` | The steps between them N times. `{n}` in them is the count. |
| `sleep MS` | Only when there is nothing to wait for. |
| `shot FILE` | A picture. Look at it. Only relative paths: CI runs each script in a folder and keeps what is written there. |
| `tree FILE`, `screen FILE` | The accessibility tree, or the text of the panes. `-` prints it. |

`DESK` names a built app to use instead of building one. The packages of the app are tested so, with every
`scripts/NAME.desk` here and the CONFIG `NAME.toml` beside it, if there is one.

It exits with 1 when a wait fails, and prints what was there. Nothing is copied to the clipboard or opened under a
script: `copied: TEXT` and `link: URL` can be waited for instead.
