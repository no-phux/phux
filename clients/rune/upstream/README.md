# Rune upstream follower

The follower ships [native OpenCode sessions in the phux app](../OPENCODE_NATIVE.md)
on desktop and iOS, keeps Rune and OpenCode on the newest qualified compatible
revisions, and advances sessions toward a normal Phux resource. **Every tick
ships one contained, evidence-based visual or UX improvement**, bumps and quiet
runs included. It runs twice daily in its own phux session where anyone
attached can watch and steer it.

| Piece | What it is |
| --- | --- |
| [`.opencode/agents/rune-upstream.md`](../../../.opencode/agents/rune-upstream.md) | Mission and rules, loaded from the worktree it runs in; may run anything except commands moving `main` around a PR |
| [`tick.sh`](./tick.sh) | One scheduled tick: heal session/worktrees, start a fresh run unless busy |
| [`install.sh`](./install.sh) | Home directory and LaunchAgent running `tick.sh` |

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
| `phux/` | Clean detached `origin/main` worktree a run starts in and loads the agent from; never edited |
| `worktrees/` | Linked change worktrees (`rune-upstream-…`, `rune-opencode-…`, `rune-release-…`) and delegated writes |
| `opencode.jsonc` | Default `rune-upstream` agent under the home only |
| `STEERING.md`, `JOURNAL.md` | Standing orders read first; agent memory, and first place `BLOCKED:` appears |
| `rune.git` | Upstream mirror for reading ranges |
| `scratch/` | Retained evidence, logs, audit inputs; `scratch/.disposable-builds/RUN/` holds rebuildable caches pruned by each tick after `RUNE_UPSTREAM_SCRATCH_KEEP_HOURS` (24) when idle |
| `tick.log` | What each tick did |

Rerun `install.sh` after `tick.sh` changes; it keeps the worktree, journal and
steering file.

## A tick

```text
tick.sh
  ├─ phux server --ensure; ensure detached origin/main worktree
  ├─ #hold on any pane, or run tagged #rune-upstream-run still
  │  working/blocked under RUNE_UPSTREAM_MAX_RUN_HOURS (10)?
  │     └─ yes → leave everything alone
  ├─ close old run; prune stale owner leases; remove merged PR worktrees
  ├─ prune idle scratch/.disposable-builds caches
  └─ launch opencode --auto --prompt "Scheduled rune-upstream tick …"
     via login shell, tagged #rune-upstream-run
```

Each run is a fresh OpenCode session; earlier ones stay listed. A crashed
pane, deleted session or missing start worktree rebuilds on the next tick. A
tick that can't read session state leaves everything alone. Resuming an
attached run for new steering restarts the current tick, not a second live
agent; keep the twice-daily schedule and busy-run guard.

## Who does the work

The main thread with the operator owns direction, integration and shipping;
the primary unattended run fills that role. Gemini 4 Neon scopes each slice,
delegates, and independently reviews code and visuals; if Neon edits assigned
files, a fresh Neon reviews them. DeepSeek V4.1 Flash implements bounded write
sets and focused tests. Start delegated worktrees from fresh `origin/main` or
a named integration commit, agree on shared interfaces, assign disjoint paths,
and keep publishing with the primary. Put delegated worktrees under the job
home's `worktrees/`; the primary removes local-only trees after integration
(the tick only detects merged PR branches). If nested delegation is
disallowed, the primary runs Flash with Neon's write set/checks and Neon still
reviews. Model IDs:
[agent spec](../../../.opencode/agents/rune-upstream.md#three-layers).

## Read the paired upstream range

`rune.git` is the persistent Rune mirror. For OpenCode, clone
`https://github.com/anomalyco/opencode.git` with
`git clone --bare --filter=blob:none --single-branch --branch dev` into the
run's scratch dir, inspect `PIN..dev -- packages/desktop` with `git -C`, then
remove that clone. Do not change upstream or clone/build in the start checkout.

## Visual/UX work on every tick

Rotate eight review categories: alignment/spacing; hierarchy/readability;
density/responsive layout; navigation/discoverability; input/touch ergonomics;
feedback/empty/error/loading; motion/responsiveness; accessibility/contrast.
Pick the strongest evidenced opportunity, recording why a next OpenCode session
task or urgent finding outranks the next category. Quiet ticks ship the next
contained native-session piece or prerequisite, not unrelated polish while a
slice is ready; a current pin is not an exemption.

[Visual review](../VISUAL_REVIEW.md) has capture commands/categories; the
agent's step 6 judges and reviews the result.

A bump moves every Rune entry in `Cargo.toml` together (`tests/policy/pins.rs`
enforces it). Release policy follows the current patch-release train in
[Releasing](../../../docs/releasing.md), not the old alpha sequence. Visual
review supplements check, packaged/native qualification and device-delivery
gates; it cannot replace them. A blocked tick reports evidence and exact remedy
rather than calling maintenance shipped.

## Ready is not CI qualification

For feature and release PRs use **Ready → genuine CI → auto-merge**. After
local validation, mark Ready, require successful normal CI on the current head,
its plan/selected lanes and `ci`/`commitlint`, then enable auto-squash.
`gh pr checks --watch` can show old draft-skipped checks before the new run
registers, and GitHub can count that skipped aggregate as passing and merge
early; neither `SKIPPED` nor `MERGED` proves the normal run passed. If a PR
still merges early, record the gap and retain exact-main CI/full-native/tag/
device gates. This does not fix the repository-wide draft-check race.

## Steering

```sh
phux attach rune-upstream          # watch the run, type to steer it
phux tag add '#rune-upstream-run' hold      # pause: ticks skip while any pane has #hold
phux tag rm '#rune-upstream-run' hold       # resume
```

Typing steers that run. A lasting order (e.g. `release: auto`) goes in
`STEERING.md`; tell the run and it writes it there.

## Scheduled iPhone updates

The follower does not build, sign, publish or install phone builds:
[`ios/phone.sh`](../ios/phone.sh)'s watcher puts each green main on the phone
within minutes and keeps `/scheduled/` current ([Native delivery](../ios/DELIVERY.md)).
A tick's closing summary links that page.

## Steering from another tailnet

The session is ordinary phux, so anyone reaching this server can attach. A
trusted person on another tailnet either shares this machine into their
tailnet or uses a [relay](../../../docs/remote.md#relays) both reach, then gets
a pairing link from `phux pair`. **A paired device controls the whole server**,
every session ([Who can do what](../../../docs/remote.md#who-can-do-what)). To
share only this job, run the follower on its own server:
`install.sh --profile rune` runs every tick against the `rune` profile, whose
paired server exposes nothing else.
