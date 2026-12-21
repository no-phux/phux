# Rune upstream follower

The follower ships [native OpenCode sessions in the phux app](../OPENCODE_NATIVE.md)
on desktop and iOS. It keeps Rune and OpenCode on the newest qualified
compatible revisions as those sessions move from a desktop lab to a normal
Phux resource. **Every tick ships one contained, evidence-based visual or UX
improvement**, including bumps and quiet runs. The follower runs twice a day
in its own phux session, where anyone attached can watch and steer it.

| Piece | What it is |
| --- | --- |
| [`.opencode/agents/rune-upstream.md`](../../../.opencode/agents/rune-upstream.md) | The agent: its mission and rules, loaded from the worktree it runs in. It may run anything except the few commands that would move `main` around a PR |
| [`tick.sh`](./tick.sh) | One scheduled tick: heal the session and worktrees, start a fresh run unless one is busy |
| [`install.sh`](./install.sh) | The home directory and a LaunchAgent that runs `tick.sh` |

## Install

On the Mac that hosts it, from a checkout of `main`:

```sh
clients/rune/upstream/install.sh              # ticks at 07:00 and 19:00
clients/rune/upstream/install.sh --hours "6 18"
launchctl kickstart "gui/$(id -u)/sh.phux.rune-upstream"   # tick now
clients/rune/upstream/install.sh --uninstall
```

The home defaults to `rune-upstream` beside the primary checkout:

| Path | Holds |
| --- | --- |
| `phux/` | The worktree a run starts in and loads the agent from, on a clean, detached `origin/main`. Nothing is edited here |
| `worktrees/` | Linked worktrees for changes (`rune-upstream-abc1234`, `rune-opencode-SLUG`, `rune-release-VERSION`) and delegated writes |
| `opencode.jsonc` | Makes `rune-upstream` the default agent for OpenCode under the home only |
| `STEERING.md` | Standing orders, read first on every run |
| `JOURNAL.md` | The agent's memory between runs, and the first place a `BLOCKED:` line shows up |
| `rune.git` | A mirror of upstream for reading ranges |
| `scratch/` | Retained evidence, logs and audit inputs. Later runs may rely on their exact bytes. |
| `scratch/.disposable-builds/RUN/` | Rebuildable caches only. Each tick removes idle run directories after `RUNE_UPSTREAM_SCRATCH_KEEP_HOURS` (24 by default) if no process holds files open. |
| `tick.log` | What each tick did |

Rerun `install.sh` after `tick.sh` changes; it keeps the worktree, journal and
steering file.

## A tick

`tick.sh` makes sure the server is up and the worktree and session exist. If
the pane tagged `#rune-upstream-run` is still `working` or `blocked` and
younger than `RUNE_UPSTREAM_MAX_RUN_HOURS` (10), it leaves it alone.
Otherwise it closes the old run and opens a new pane running
`opencode --auto --prompt "Scheduled rune-upstream tick ..."` through your
login shell, tagged `#rune-upstream-run`. Each run is a fresh OpenCode
session; earlier ones stay in OpenCode's session list. A pane that crashed,
a session someone deleted, or a start worktree that went missing is rebuilt
on the next tick, and a change worktree whose PR merged is removed. A tick that can't
read the session's state leaves everything alone.

An attached run resumed to apply new steering is the current tick's restart,
not a reason to spawn a second live agent. Keep the twice-daily schedule and
the existing busy-run guard.

## Who does the work

The main thread with the operator owns product direction, integration and
shipping; the primary run fills this role unattended. Gemini 4 Neon
orchestrates each slice and independently reviews code and visuals. Neon
may edit its own assigned files, in which case another Neon reviews the
result. DeepSeek V4.1 Flash implements bounded write sets and runs focused
tests. Start those worktrees from fresh `origin/main` or a named integration
commit, agree on overlapping interfaces before parallel edits, and keep
publishing with the primary. Put each delegated worktree under the job
home's `worktrees/`; the primary removes local-only worktrees after
integration, because the tick can only detect merged PR branches.
If the harness disallows nested delegation, the primary launches Flash
with Neon's write set and acceptance checks; Neon still reviews the result.
Model IDs are in the
[agent spec](../../../.opencode/agents/rune-upstream.md#three-layers).

## Read the paired upstream range

`rune.git` is the persistent Rune mirror. For OpenCode, clone
`https://github.com/anomalyco/opencode.git` with `git clone --bare --filter=blob:none --single-branch --branch dev`
into the run's scratch directory, inspect `PIN..dev -- packages/desktop` with `git -C`, and
remove that clone after inspection. Do not change the upstream repository
or use the start checkout as a clone/build location.

## Visual/UX work on every tick

The follower rotates eight review categories: alignment/spacing; hierarchy/
readability; density/responsive layout; navigation/discoverability; input/
touch ergonomics; feedback/empty/error/loading; motion/responsiveness; and
accessibility/contrast. Pick the strongest evidenced opportunity, recording
why the next OpenCode session task or an urgent finding takes priority over
the next category. Quiet ticks ship the next contained native-session piece
or a prerequisite, not unrelated polish while a session slice is ready.
A current pin is not a no-work exemption.

[Visual review](../VISUAL_REVIEW.md) has the capture command and the
categories; the agent's step 6 is how a tick judges and reviews the result.

A bump moves every Rune entry in `Cargo.toml` together;
`tests/policy/pins.rs` fails otherwise.
The release policy follows the current patch-release train in
[Releasing](../../../docs/releasing.md), not the historic alpha sequence.
Visual review supplements all existing check, packaged/native qualification
and device-delivery gates; it cannot replace them. A truly blocked tick
reports the evidence and exact remedy rather than calling maintenance shipped.

## Ready is not CI qualification

For feature **and release** PRs, use **Ready → genuine CI → auto-merge**.
After local validation, mark Ready, then require successful normal CI on the
current head, its plan/selected lanes, and `ci`/`commitlint` before enabling
auto-squash. `gh pr checks --watch` can return only old draft-skipped checks
before the new run registers. GitHub can count that skipped aggregate as passing
and merge early; neither `SKIPPED` nor `MERGED` proves the normal run passed.
If a PR nevertheless merges prematurely, record that gap and retain exact-main
CI/full-native/tag/device gates. This job-level ordering does not fix the
repository-wide draft-check race.

## Steering

```sh
phux attach rune-upstream          # watch the run, type to steer it
phux tag add '#rune-upstream-run' hold      # pause: ticks skip while any pane has #hold
phux tag rm '#rune-upstream-run' hold       # resume
```

Typing into the live run steers that run. An order that should last, such as
`release: auto`, goes in `STEERING.md`; tell the run and it writes it there.

## Scheduled iPhone updates

The follower does not build, sign, publish or install phone builds:
[`ios/phone.sh`](../ios/phone.sh)'s watcher puts each green main on the phone
within minutes and keeps the permanent `/scheduled/` page current
([Native delivery](../ios/DELIVERY.md)). A tick's closing summary links that
page.

## Steering from another tailnet

The session is ordinary phux, so anyone who can reach this server can attach
to it. A trusted person on another tailnet either gets this machine shared
into their tailnet, or a [relay](../../../docs/remote.md#relays) both can reach,
and then a pairing link from `phux pair`. **A paired device controls the
whole server**, every session on it ([Who can do what](../../../docs/remote.md#who-can-do-what)).
To give a co-steerer this job and nothing else, run the follower on its own
server: `install.sh --profile rune` runs every tick against the `rune` profile,
and pairing that profile's server shares nothing else.
