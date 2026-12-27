#!/usr/bin/env bash
# Standalone workspace + real embedded editor + headless and TWO real TUI PTYs.
# Supply the SAME CHECKOUT's dev CLI, not an installed production binary, and
# phux2.sock after it for a 2.0 server.
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
phux=$(python3 -c 'import pathlib,sys; print(pathlib.Path(sys.argv[1]).resolve())' "${1:-target/debug/phux}")
socket=${2:-s}
work=$(mktemp -d /tmp/phux-nvim-check.XXXXXX)
trap 'rm -rf "$work"' EXIT
export CARGO_TARGET_DIR=$work/target
cargo test --locked --manifest-path "$here/Cargo.toml"
python3 "$here/tests/build_test.py"
python3 "$here/build.py"
export PHUX_NVIM_BIN=$here/bin/phux-nvim
python3 -m venv "$work/venv"
"$work/venv/bin/pip" --disable-pip-version-check -q install -r "$here/tests/requirements.txt"
"$work/venv/bin/python" "$here/tests/fence.py"
"$work/venv/bin/python" "$here/tests/daemon.py"
bash "$here/tests/e2e.sh" "$phux" "$socket"
"$work/venv/bin/python" "$here/tests/lifecycle.py" "$phux" "$socket"
"$work/venv/bin/python" "$here/tests/attached.py" "$phux" "$socket"
