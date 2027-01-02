# The phux CLI, client and server in one binary, built from source:
# `nix build`, `nix run`, `nix profile install github:no-phux/phux`.
#
# libghostty-vt-sys would download a prebuilt engine or clone Ghostty, and the
# Nix sandbox allows neither. So phux's own engine, in Blood, is built first
# (nix/blood-engine.nix) and handed over through GHOSTTY_DIR.
#
# Blood builds no static library for an Intel Mac. There alone the engine is
# libghostty, built the way build.rs builds it, with that commit's own Zig
# package set and the pinned Zig release. `bun tools/main.ts ghostty-pin` fails when
# ghosttyRev drifts from build.rs.
#
# Built with crane in two derivations: the dependency graph (keyed on the
# Cargo manifests and Cargo.lock only) and the workspace on top of it, so a
# source change rebuilds phux's own crates, not ~600 dependencies. CI pushes
# both, and the engine, to phux.cachix.org (flake.nix nixConfig), so
# `nix profile install` substitutes instead of compiling.
{
  lib,
  stdenv,
  callPackage,
  cctools,
  xcbuild,
  mold,
  crane,
  toolchain,
  zigPinned,
}:
let
  # The package needs only rustc and cargo for the host.
  craneLib = crane.overrideToolchain (
    _:
    toolchain.override {
      extensions = [ ];
      targets = [ ];
    }
  );
  ghosttyRev = "c477621ed16b86de5ea497f98c6f8b1c5704216d";
  # Fetched at evaluation (no import-from-derivation) so deps/packages.nix
  # can be imported from it.
  ghosttySrc = builtins.fetchTree {
    type = "github";
    owner = "phall1";
    repo = "ghostty";
    rev = ghosttyRev;
    narHash = "sha256-669n8tlPZwLD3gZZ0sFTcxdSD6/ld+oQXB5GCHycWTg=";
  };
  engine =
    if stdenv.hostPlatform.system == "x86_64-darwin" then
      libghosttyVt
    else
      callPackage ./blood-engine.nix { };
  ghosttyZigDeps = callPackage "${ghosttySrc}/deps/packages.nix" { zig_0_17 = zigPinned; };
  libghosttyVt = stdenv.mkDerivation {
    pname = "libghostty-vt";
    version = builtins.substring 0 12 ghosttyRev;
    src = ghosttySrc;
    # Ghostty's Darwin build runs `xcrun nmedit`.
    nativeBuildInputs = [
      zigPinned
      cctools
      xcbuild
    ];
    dontConfigure = true;
    dontInstall = true;
    dontFixup = true;
    # build.rs's flags for a release build.
    buildPhase = ''
      runHook preBuild
      export ZIG_GLOBAL_CACHE_DIR="$TMPDIR/zig-global-cache"
      zig build -Demit-lib-vt=true -Doptimize=ReleaseFast -Dcpu=baseline \
        -Demit-xcframework=false -Dapp-runtime=none \
        --system ${ghosttyZigDeps} --cache-dir "$TMPDIR/zig-cache" --prefix "$out"
      runHook postBuild
    '';
  };
  cargoToml = builtins.fromTOML (builtins.readFile ../Cargo.toml);
  # What the workspace build reads: manifests, crates, the files crates
  # include_str! from outside crates/, and the distros and plugins
  # crates/phux/build.rs bundles. Clients, web assets and CI config stay out,
  # so editing them does not change the build's inputs.
  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../Cargo.toml
      ../Cargo.lock
      ../.cargo
      ../crates
      ../docs
      ../scripts
      ../.agents
      ../packaging
      ../distros
      ../plugins
      ../LICENSE
      ../NOTICE
      ../THIRD-PARTY-NOTICES.md
    ];
  };
  commonArgs = {
    inherit src;
    pname = "phux";
    inherit (cargoToml.workspace.package) version;
    strictDeps = true;
    cargoExtraArgs = "--locked --bin phux";
    # .cargo/config.toml links Linux targets with mold.
    nativeBuildInputs = lib.optional stdenv.hostPlatform.isLinux mold;
    env.GHOSTTY_DIR = "${engine}";
  };
  # The network code that phux in Blood carries (nix/phux-blood.nix). There is no engine in it.
  edgeArgs = (removeAttrs commonArgs [ "env" ]) // {
    pname = "phux-edge";
    cargoExtraArgs = "--locked -p phux-pairing --bin phux-edge";
    doCheck = false;
  };
  edge = craneLib.buildPackage (
    edgeArgs
    // {
      cargoArtifacts = craneLib.buildDepsOnly (edgeArgs // { cargoCheckCommand = "true"; });
    }
  );
  # Dependencies only: no `cargo check` pass and no dev-dependencies, since
  # the package runs neither clippy nor tests.
  cargoArtifacts = craneLib.buildDepsOnly (
    commonArgs
    // {
      cargoCheckCommand = "true";
      doCheck = false;
    }
  );
in
craneLib.buildPackage (
  commonArgs
  // {
    inherit cargoArtifacts;

    # `nix build .#phux.engine` builds the engine alone.
    passthru = { inherit engine edge; };

    # The suite needs PTYs, sockets and the test runner; CI runs it.
    doCheck = false;

    postInstall = ''
      install -Dm755 packaging/phux-mcp "$out/bin/phux-mcp"
      install -Dm644 -t "$out/share/doc/phux" LICENSE NOTICE THIRD-PARTY-NOTICES.md
    '';

    doInstallCheck = true;
    installCheckPhase = ''
      $out/bin/phux --version | grep -F "$version"
      bash packaging/check-engine-notice.sh \
        "$out/share/doc/phux/THIRD-PARTY-NOTICES.md" "$out/bin/phux"
      $out/bin/phux-mcp --help >/dev/null
    '';

    meta = {
      description = "A terminal multiplexer whose server you can drive from code";
      homepage = "https://phux.sh";
      license = lib.licenses.asl20;
      mainProgram = "phux";
      platforms = lib.platforms.darwin ++ lib.platforms.linux;
    };
  }
)
