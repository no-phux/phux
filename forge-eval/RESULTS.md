# Forge results

Machine: Apple Silicon Mac mini (phalls-mac-mini), macOS. rustc `1.100.1` for both
backends. Raw logs stay local in `.worktrees/phux/forge-eval-out/<version>/`.

## Verdict log

| Date | Forge | phux main | Verdict |
|---|---|---|---|
| 2026-12-05 | v0.1.3 (3b644fe08c9d) | 208f46832 | **Hold.** Builds 5× faster with no fallback crates and no codegen-attributable test failures. Runtime is within a few percent but slightly worse, and consistently so (see below). Three releases shipped the same day. phux would also need a toolchain move to 1.100.1. Keep checking. |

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

- phux does not build on rustc 1.100.1 as is: `ExitCode` became `#[must_use]`
  and phux denies `unused_must_use` (`crates/phux/src/commands/agent/tree.rs`).
  This branch carries a one-line fix. It is needed for any toolchain bump,
  whether or not Forge is adopted.
- Forge needs `RUSTC_BOOTSTRAP=1` on the crates it compiles, which it scopes
  itself, and a `1.100.1` or `nightly-2026-11-13` toolchain.

### Ship criteria (not yet met)

- Runtime regressions within noise: `ls` round trip ≤ +1% and RSS ≤ +2%, over
  ≥2 consecutive releases.
- phux's own gate (`just check` lanes over nextest) green under Forge.
- phux on a toolchain Forge supports.
