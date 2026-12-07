# Forge results

Machine: Apple Silicon Mac mini (phalls-mac-mini), macOS. rustc `1.100.1` for both
backends. Raw logs stay local in `.worktrees/phux/forge-eval-out/<version>/`.

## Verdict log

| Date | Forge | phux main | Verdict |
|---|---|---|---|
| 2026-12-07 | v0.1.5 (2a4f5b392c08) | 9e085e5b3 | **Hold.** Same picture as v0.1.3. Builds are 4.9× faster with no fallback crates. Flood throughput is now 2.4% better. Server RSS is +8.2% and the `ls` round trip +1.9%, worse in all 5 rounds. Both are still past the ship criteria. No codegen-attributable test failures. |
| 2026-12-05 | v0.1.3 (3b644fe08c9d) | 208f46832 | **Hold.** Builds 5× faster with no fallback crates and no codegen-attributable test failures. Runtime is within a few percent but slightly worse, and consistently so (see below). Three releases shipped the same day. phux would also need a toolchain move to 1.100.1. Keep checking. |

## Adoption (2026-12-07)

phux moved to rustc 1.100.1, and Forge v0.1.5 now compiles the developer
builds (`just build`, `build-lean`, `build-release`, `install-dev`).
Tests, gates, CI and release packaging stay on LLVM. Also measured, on the
debug profile through the mbx wrapper: a warm rebuild after touching
`crates/phux-server/src/lib.rs` takes 9 s with Forge and 40 s with Cargo,
twice each. A no-op `just build` takes 0 s. The release builds keep the
runtime deltas below, so a release-profile `phux` built locally uses about
8% more server RSS than the shipped one.

## v0.1.5 against phux 9e085e5b3

Same method as v0.1.3, with 5 runtime rounds.

| | LLVM | Forge | Δ |
|---|---|---|---|
| Clean release build | 381 s | 78 s | **−80%** |
| `phux` size | 53,266,032 B | 51,639,280 B | −3.1% |
| `phux-mcp` size | 13,340,832 B | 14,598,480 B | +9.4% |
| Crates sent back to LLVM | — | 0 | |
| `phux --version` | 7.21 ms | 7.07 ms | −2.0% |
| `phux ls --json` round trip | 7.60 ms | 7.74 ms | **+1.9%** (5/5 rounds) |
| 3M-line PTY flood | 370 ms | 361 ms | −2.4% (4/5 rounds) |
| Server RSS after flood | 33.7 MB | 36.4 MB | **+8.2%** (5/5 rounds) |
| Server CPU time | 0.46 s | 0.46 s | 0 |
| Tests passed / failed | 2127 / 69 | 2122 / 71 | |

The failure sets differ by two Forge-only failures:
`an_agent_principal_cannot_approve_even_when_it_arrives_on_an_owner_socket` and
`a_connected_enrollment_peer_without_a_stream_keeps_the_admission_deadline`
(the second also flaked under LLVM on v0.1.3). Both passed 5/5 alone under
both backends.

## v0.1.3 against phux 208f46832

### Build (clean, `--release -p phux -p phux-mcp`, full LTO, `--no-store`, no mbx)

| | LLVM | Forge | Δ |
|---|---|---|---|
| Wall time | 357 s | 71 s | **−80%** |
| `phux` size | 51,180,576 B | 50,146,992 B | −2.0% |
| `phux-mcp` size | 12,876,192 B | 14,385,632 B | +11.7% |
| Crates sent back to LLVM | — | 0 | |

### Runtime (isolated server, 3 interleaved rounds, medians)

| | LLVM | Forge | Δ |
|---|---|---|---|
| `phux --version` (30 runs) | 7.17 ms | 7.05 ms | −1.7% |
| Server spawn to first `ls` OK | 56.2 ms | 62.9 ms | +12% (noisy: 55–80 ms both) |
| `phux ls --json` round trip (100 runs) | 7.51 ms | 7.71 ms | **+2.7%** (every round) |
| 3M-line PTY flood to `wait --until` | 359 ms | 366 ms | +2.1% |
| Server RSS after flood | 33.5 MB | 35.7 MB | **+6.5%** (every round) |
| Server CPU time | 0.43 s | 0.45 s | +4.7% |

### Correctness (`forge test` on phux-protocol, phux-terminal, phux-client-core, phux-server)

| | LLVM | Forge |
|---|---|---|
| Passed / failed | 2091 / 68 | 2093 / 68 |
| Wall time (cold) | 102 s | 81 s |

67 failures are the same under both backends: `cargo test` runs tests in one
process, and phux's gate uses nextest, so these come from the harness or the
environment, not from Forge. Each backend had one failure of its own,
`a_refused_end_report_backs_off_instead_of_livelocking` (Forge) and
`a_connected_enrollment_peer_without_a_stream_keeps_the_admission_deadline`
(LLVM). Both passed 5/5 alone under both backends, so they are load flakes.

### Notes

- phux did not build on rustc 1.100.1: `ExitCode` became `#[must_use]` and
  phux denies `unused_must_use` (`crates/phux/src/commands/agent/tree.rs`).
  This was fixed with the toolchain move.
- Forge needs `RUSTC_BOOTSTRAP=1` on the crates it compiles, which it scopes
  itself, and a `1.100.1` or `nightly-2026-11-13` toolchain.

### Ship criteria (not yet met)

- Runtime regressions within noise: `ls` round trip ≤ +1% and RSS ≤ +2%, over
  ≥2 consecutive releases.
- phux's own gate (`just check` lanes over nextest) green under Forge.
- phux on a toolchain Forge supports.
