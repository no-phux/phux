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
  x86_64-darwin = throw "there is no phux for an Intel Mac any more. The last one is 2.2.2: nix profile install github:no-phux/phux/v2.2.2";
}
.${stdenv.hostPlatform.system} or blood
