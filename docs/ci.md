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
| release bot PR (`release-please--*`, `rune-release/*`) | full Linux qualification; Apple once, on `main` |
| merge group, `main` push | full Rust pool plus what the diff needs; native setup and rust icount mandatory |

The `ci` job aggregates the lanes and is the required check; a skipped lane
passes only where the plan allowed the skip.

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

A `main` push whose exact tree a pull request or merge group already
validated with the same lanes reuses that receipt
([`receipt.ts`](../tools/src/routing/receipt.ts)) and runs only the lanes
`reused` in `plan.ts` keeps: ffi, native setup and rust icount.

```text
PR or merge group validates tree T, lanes L ──► validation receipt (tree T, lanes L)
main push at tree T ──► reuse receipt; run kept lanes + only diff-required others
```

Metadata-only root release bumps (`Cargo.toml` workspace version, matching
workspace lock entries, changelogs, and skill/integration versions) may also
reuse a verified `rune-macos` content receipt
([`content-hash.ts`](../tools/src/routing/content-hash.ts)) when an earlier
qualified run proved identical Rune source content. Any missing or failed
native qualification, code change, lock mismatch, or compiled `news.json`
edit fails closed and runs full Apple qualification.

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

`main` has no merge queue. A pull request merges once `ci` and `commitlint`
pass on its own diff; the slow lanes first run on the `main` push. A red
`main` blocks a release, not a merge. When a `ci` or `rune-macos` push run on
`main` fails, [`main-red.yml`](../.github/workflows/main-red.yml) opens one
`ci/main-red` issue listing the suspect commits and closes it once every
tracked workflow is green again. Fix forward or revert the suspect.

## The Linux packages of Rune

A `main` push that touches Rune packages it for both Linux hosts and launches
the archive. The build is optimized, as it ships, only when the push changes
what decides the package: Rune's `Cargo.toml` or `Cargo.lock` (so each version
bump), its packaging, the workflow or the toolchain
([`RUNE_PACKAGE_PATHS`](../tools/src/routing/plan.ts)). Any other push takes an
unoptimized build through the same steps, about ten minutes faster. The
release train's PR, at most every two hours, and the tag always build what
ships, and the tag publishes only after its own archives have launched.

## Native Apple qualification

`ci.yml` tests Rune on Linux. [Apple checks](../.github/workflows/rune-macos.yml)
run on `main` and on demand; at night only the frame times are measured. A
merge group requires the Apple workflow to pass. A pull request never waits
for a Mac, a release PR included: its merge commit is qualified once, on
`main`, and nothing ships before that. The run is read-only, without signing
secrets.

All workflows share five Mac runners, and a publish must always find one. So
a Rune run holds at most two of them, and `nix-package` holds one, every six
hours and when the Nix files change. One job builds both iOS apps, and one
runs the four journeys one after the other, each with a simulator, server and
evidence of its own. Two simulators at once are too much for these Macs.

```text
macos (tests, package, launch) → macos-motion (every lint, frame times; nightly or by hand)
ios-native (simulator and device apps) → ios-qualify (QUIC, WSS, with and without OpenCode)
```

A push lints on the Mac what only a Mac compiles, in the build of the tests and
of the apps: `RUSTC_WORKSPACE_WRAPPER=clippy-driver` makes clippy the compiler
of our own crates, and `CARGO_BUILD_WARNINGS=deny` fails on a warning. Linux
lints everything else on each push. Other sets of features and the docs are
linted on a Mac at night. The iOS job builds the server first, so that the
desktop job launches the app against the same one.

What a release needs:

- **Stable CLI draft** (`release.yml`): a green `main` push `ci` for the
  exact tagged SHA, plus a full native receipt (both Apple legs, same tree).
- **Rune tag** (`bun tools/main.ts ci-green SHA`): the same push proof and
  native receipt. Only when no push run exists for that SHA, one successful
  `merge_group` run of it counts instead, if `main` contains the SHA, every
  job the push plan requires passed (or an identical-tree receipt proves it),
  and its called `rune-macos` passed
  ([`queue-ci.ts`](../tools/src/release/queue-ci.ts)). A push run still in
  progress blocks the tag.

Missing or expired proof holds a draft; rerun the qualified push.

## Concurrency

- `main` pushes: Linux CI and Apple planning run per SHA. An ordinary
  native build finishes while one more waits. A
  newer selected build replaces the pending one and runs the full suite.
  Docs-only pushes and receipt hits cannot displace native work. A displaced
  SHA gets no validation receipt and cannot ship without fresh proof.
  Release metadata, release-manifest pushes, Rune bumps with release notes,
  merge groups and dispatches have independent build groups.
- Pull requests: updates and the closing event share one latest-wins group
  keyed `<head repo>:refs/heads/<head ref>`, so a merged PR's close cancels
  its run in flight.
- Dispatches: `<repo>:<ref>`, so a tag cannot cancel a same-named branch. In
  `rune-macos.yml` they also sit in their own `dispatch:` namespace, so a
  standalone pull request's ready/sync/close cannot cancel an exact-head
  manual run; repeated dispatches on one ref still coalesce.
- Merge groups: their own queue ref.

Colons separate the parts because neither repository nor branch names allow
them. `rune-macos.yml` prefixes its groups `required:`, `standalone:` or
`dispatch:`, unlike the calling `ci`, so the required child cannot cancel
itself or be cancelled by the cheap check.

## Runners and caches

`just test-archive` compiles once. Unit and end-to-end jobs share the
nextest archive and run in the `test-archive` Nix shell. It includes Bun
for the native chat test.

Rust lint runs in two halves. Rune runs lint and two shards of its tests in
parallel, on x86_64; aarch64 is packaged and launched. On macOS the frame times are measured
in the nightly `rune-macos` run only, and by dispatch; when they pass the
budget twice, the run fails and `train-alert.yml` opens an issue. Use `just rune-check` for the local checks.

Pull requests only restore caches. Pushes to `main` and the
[cache warmer](../.github/workflows/cache-warm.yml) save them. GitHub keeps
10 GB in all and drops what was not used longest, so only a job that pull
requests or a release wait for keeps one, and the Mac desktop job. Rune caches omit Cargo's Git
history and installed binaries.
