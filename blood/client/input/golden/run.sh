#!/usr/bin/env bash
# Runs phux's own Rust input code and prints what it makes of a set of inputs. The golden tests beside
# this folder hold its answers.
#   run.sh decode < HEX_LINES     one line of events for each line of bytes
#   run.sh keymap < CASES         see main.rs
# It copies the two source files that need no engine, so nothing but phux-config and phux-protocol
# is built.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../../../.." && pwd)"
work="${PHUX_GOLDEN_DIR:-$root/target/input-golden}"
mkdir -p "$work/src" "$work/core/src"
cp "$here/main.rs" "$work/src/main.rs"
cp "$root/crates/phux-client/src/attach/input.rs" "$work/src/input.rs"
cp -r "$root/crates/phux-client/src/attach/input" "$work/src/"
cp "$root"/crates/phux-client-core/src/{keys,motion}.rs "$work/core/src/"
echo 'pub mod keys; pub mod motion;' > "$work/core/src/lib.rs"
cat > "$work/core/Cargo.toml" <<EOF
[package]
name = "phux-client-core"
version = "0.0.0"
edition = "2024"
[dependencies]
phux-protocol = { path = "$root/crates/phux-protocol" }
EOF
cat > "$work/Cargo.toml" <<EOF
[package]
name = "input-golden"
version = "0.0.0"
edition = "2024"
[workspace]
[dependencies]
phux-client-core = { path = "core" }
phux-protocol = { path = "$root/crates/phux-protocol" }
phux-config = { path = "$root/crates/phux-config" }
tracing = "0.1"
toml = "*"
EOF
[ -e "$work/Cargo.lock" ] || cp "$root/Cargo.lock" "$work/Cargo.lock"
cargo build --quiet --manifest-path "$work/Cargo.toml" --target-dir "$work/target" >&2
exec "$work/target/debug/input-golden" "$@"
