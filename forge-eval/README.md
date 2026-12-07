# Forge evaluation

Recurring check of [Forge](https://github.com/0xtlt/forge), a rustc codegen
backend that replaces LLVM, against phux. Forge compiles the developer builds on
`main` (`just build`, `build-release`, `install-dev`; see docs/development.md).
Each new Forge release is measured here again before phux keeps using it.

## Procedure (one run per Forge release)

1. `~/.forge/bin/forge self-update --check`. If the installed version already
   has a row in [RESULTS.md](./RESULTS.md) and nothing new is released, skip the run.
2. `forge-eval/build.sh OUT`: clean release builds of `phux` and `phux-mcp`
   with `--llvm` and with Forge. Both use the same rustc (`1.100.1`, Forge's
   stable plugin, which `rust-toolchain.toml` also pins) and `--no-store`, so
   the store does not affect the timing.
3. `python3 -I forge-eval/runtime.py OUT/runtime.json llvm=OUT/target-llvm/release forge=OUT/target-forge/release`:
   isolated servers (own HOME, XDG dirs and socket), interleaved rounds. It
   measures CLI startup, server readiness, `ls --json` round trips, a 3M-line
   PTY flood, and server RSS and CPU.
4. Correctness: `forge +1.100.1 test` on the core crates. See RESULTS.md for
   the crate set.
5. Add a row to RESULTS.md and commit it to `forge`.
