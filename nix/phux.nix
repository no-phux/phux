# What `phux` is on each system.
{
  callPackage,
  stdenv,
  toolchain,
  zigPinned,
  crane,
  bun,
}:
let
  rust = callPackage ./package.nix { inherit toolchain zigPinned crane; };
  # Of the one in Rust it has the engine with its compiler, and phux-edge.
  blood = callPackage ./phux-blood.nix { inherit rust bun; };
in
{
  aarch64-darwin = callPackage ./phux-mac.nix { inherit (rust) meta; };
  # Blood publishes no compiler that runs on an Intel Mac.
  x86_64-darwin = rust;
}
.${stdenv.hostPlatform.system} or blood
