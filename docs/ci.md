---
group: internals
order: 7
---

# CI

Run `just check --dry-run` to see which checks your change needs.

## Routing

[`routes.ts`](../tools/src/routing/routes.ts) classifies changed paths.
[`plan.ts`](../tools/src/routing/plan.ts) selects the recipes that
`just check` and CI run. A library change includes its dependents' tests.
Docs usually need only `just guards`, unless a test reads them.
Unknown paths run everything.

```text
changed paths → plan → selected jobs → ci (required)
                  ↑
           event + reusable results
```

| Event | Lanes |
| ----- | ----- |
| draft pull request | none; reports `ci (draft)` ([arming](#drafts-and-automated-arming)) |
| pull request | what the diff affects, Linux only; native setup and rust icount path-scoped |
| release bot PR (`release-please--*`, `rune-release/*`) | `ci` in full; everything else once, on `main` |
| `main` push | full Rust pool plus what the diff needs; native setup and rust icount mandatory |

The `ci` job aggregates the lanes and is the required check; a skipped lane
passes only where the plan allowed the skip.

### One home for each check

`blood.yml` runs beside `ci.yml` on each push to `main`. Native setup and the
instruction counts are then `ci.yml`'s, and so are lint, the agent integrations
and the phone client when it selects them. On a branch, and every four hours
on `main`, `ci.yml` does not run and `blood.yml` does all of them itself. Both
run phux's tests: `ci.yml` with libghostty, as somebody builds phux from
source, and `blood.yml` with the engine that ships.

A stable release needs both runs green for its commit.

## Drafts and automated arming

A draft, release trains included, skips the plan and reports only
`ci (draft)`, with no receipt, so required `ci` is absent rather than red.
Draft state cannot revoke an older same-SHA `ci`, so automation keeps
auto-merge off until this read-only gate passes:

```sh
bun tools/main.ts pr-ready-ci PR_NUMBER EXPECTED_FULL_SHA
```

It needs an open, ready, same-repository PR on `main` at that head whose
newest normal `ci` run (successful `plan`, `ci` and `Strict CI aggregate v2`)
and `commitlint` started after the latest ready transition. Ambiguous,
pending, stale or missing evidence refuses. Never rerun CI or cycle
draft/ready to get past it on the same head; the release trains return a PR
that cannot merge to draft only so it is rebuilt. The caller binds the merge
to the head with `gh pr merge --match-head-commit`.

## Receipts

A `main` push whose exact tree a pull request already validated
with the same lanes reuses that receipt
([`receipt.ts`](../tools/src/routing/receipt.ts)) and runs only the lanes
`reused` in `plan.ts` keeps: native setup and rust icount.

```text
PR validates tree T, lanes L ──► validation receipt (tree T, lanes L)
main push at tree T ──► reuse receipt; run kept lanes + only diff-required others
```

Metadata-only root release bumps (`Cargo.toml` workspace version, matching
workspace lock entries, changelogs, and skill/integration versions) may also
reuse a verified `rune-macos` content receipt
([`content-hash.ts`](../tools/src/routing/content-hash.ts)) when an earlier
qualified run proved identical Rune source content. Any missing or failed
native qualification, code change or lock mismatch
fails closed and runs full Apple qualification.

## Stale reverts

A branch carrying stale copies of files can put another PR's change back
without a conflict or a visible review hunk. The required `commitlint` job
also runs `bun tools/main.ts stale-revert-check --base BASE --head HEAD`
([`stale-revert.ts`](../tools/src/policy/stale-revert.ts)). For each line the
PR removes, `git blame` at the merge base names the commit that wrote it. The
check fails, naming that commit and the files, when the PR's added lines
there are mostly (two thirds, at least three) the lines that commit removed.
Editing those lines further adds new text and passes. Run it locally with no
arguments to compare `HEAD` with `origin/main`.

To undo a change on purpose, title the PR `revert: ...` (or GitHub's
`Revert "..."`), or name the commit in the PR body or a commit message with
`Reverts: <sha>` or `Reverts: #<PR>`. `git revert`'s own
`This reverts commit <sha>.` line also counts. A named waiver covers only that
commit.

## After the merge

`main` has no merge queue. Linux checks come before the merge: a pull request
merges once `ci` and `commitlint` pass on its own diff. The slow lanes and the
Macs run on the `main` push. So who changes a Mac job, or a script it runs,
first dispatches it on the branch, and merges by hand that very commit once the
run is green, never with auto-merge.

A push to `main` is planned from everything since the last commit on which the same
workflow was green, not from its own changes alone
([`last-green.ts`](../tools/src/routing/last-green.ts)). So a run that was cancelled
or gave way to a newer one leaves no hole. A release commit runs every lane of `ci`.

A red `main` blocks a release, not a merge. When a `ci` or `rune-macos` push run on
`main` fails, [`main-red.yml`](../.github/workflows/main-red.yml) opens one
`ci/main-red` issue listing the suspect commits and closes it once every
tracked workflow is green again. Fix forward or revert the suspect.

## Native Apple qualification

`ci.yml` tests the phone client on Linux. [Apple checks](../.github/workflows/rune-macos.yml)
run on `main` and on demand. A
pull request never waits for a Mac, a release PR included (only the installer's own
smoke test takes one): its merge commit is
qualified once, on `main`, and nothing ships before that. The run is read-only,
without signing secrets.

Side branches have two of the five Mac runners between them: their Mac jobs wait
for each other in the concurrency groups `mac-side-1` and `mac-side-2`, and a job
of `main` waits for a Mac behind at most those two that already run.
Which group a job takes depends on its commit, so that neither is full while the
other is empty, and two jobs that start together take both.

All workflows share five Mac runners, and a publish must always find one. So
a Rune run starts on two of them, and `nix-package` holds one, every six
hours and when the Nix files change on `main`. One Mac builds the simulator app, once for
both journeys, and one the device app. Then each journey has a Mac, simulator,
server and evidence of its own: two simulators at once are too much for one of
these Macs.

```text
ios-native (simulator app) → ios-qualify (QUIC)
                           → ios-qualify (WSS)
ios-device (device app, tailnet tests)
```

A push lints on the Mac what only a Mac compiles, in the build of the apps: `RUSTC_WORKSPACE_WRAPPER=clippy-driver` makes clippy the compiler
of our own crates, and `CARGO_BUILD_WARNINGS=deny` fails on a warning. Linux
lints everything else on each push.

`mac-upgrade` in `build-cli.yml` and `build-rust.yml` upgrades servers from what people have to the signed Mac files, and `packaging/tried-first.sh`
lets nothing else be published. It is red when it could not fetch a published file, or when this build is not newer than what is
out. Nothing is rerun for that, as everywhere here. `next` and `blood` try again with their next build. A numbered release stays
a draft, and the next run of `release.yml` builds it again ([stable](./releasing.md#stable)). Never take the check out to get a
release through.

The archives that a branch gets from `blood.yml` with `package` are releases of their channel like any other. Nothing in them
tells them apart, so such a phux takes the place of the one that you work with. Try it with `PHUX_PROFILE=dev`.

What a release needs:

- **Stable CLI draft** (`release.yml`): a green `main` push `ci` for the
  exact tagged SHA, plus a full native receipt (same tree).

Missing or expired proof holds a draft; rerun the qualified push.

## Concurrency

- `main` pushes: `ci`, `blood` and `rune-macos` each finish the run they have,
  and of the commits that wait only the newest stays. It is planned from the
  last green commit, so it tests, and publishes, what the others changed. A
  commit that gave way has no validation receipt and cannot ship without fresh
  proof. A release commit, of phux or of the phone, waits for nobody.
- Pull requests: updates and the closing event share one latest-wins group
  keyed `<head repo>:refs/heads/<head ref>`, so a merged PR's close cancels
  its run in flight.
- Dispatches: `<repo>:<ref>`, so a tag cannot cancel a same-named branch. In
  `rune-macos.yml` they also sit in their own `dispatch:` namespace, so a
  standalone pull request's ready/sync/close cannot cancel an exact-head
  manual run; repeated dispatches on one ref still coalesce.

Colons separate the parts because neither repository nor branch names allow
them. `rune-macos.yml` prefixes its groups `standalone:` or `dispatch:`.

## A server started by hand

Start a server for a trial with `env -i`, or with every `XDG_*` and `PHUX_*`
unset, and a `HOME`, a socket and loopback ports of its own. `HOME` alone is not
enough: a session sets `XDG_DATA_HOME` and the like, and the server then
writes to the directories of the phux that you use. The runner of the
tests, `dev/test-env-runner.sh`, unsets only `PHUX_*`.

## Runners and caches

`just test-archive` compiles once. Unit and end-to-end jobs share the
nextest archive and run in the `test-archive` Nix shell. It includes Bun
for the native chat test. In `blood.yml` the page tests have a job of their own
beside the unit shards.

A change under `blood/` alone compiles no Rust: its jobs take the archive and
`phux-edge` that an earlier run made of the same sources. A run that publishes
nothing takes them from runs on `main`'s commits and on those before its own;
what is published takes them from `main` or builds them. A change to the
engine still links the Rust tests anew.

Rust lint runs in two halves. Rune runs lint and two shards of its tests in
parallel, on x86_64. Use `just rune-check` for the local checks.

Pull requests only restore caches. Pushes to `main` and the
[cache warmer](../.github/workflows/cache-warm.yml) save them. GitHub keeps
10 GB in all and drops what was not used longest, so only a job that pull
requests or a release wait for keeps one. Jobs share one only when they compile
with the same flags. Rune caches omit Cargo's Git history and installed
binaries.

The simulator app and the command line for a commit start from the compiled
dependencies that `main` stored. A stable release compiles everything, and
the device app does too, as nothing waits for it.
