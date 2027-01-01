# phux's terminal engine, written in Blood (blood/engine/README.md), and the compiler
# that builds it. tools/src/dev/blood.ts does the same outside Nix.
#
# .config/blood-toolchain.json pins both, so moving the pin needs no hash here:
# the compiler's source and the packages the engine uses are fetched by commit,
# and the release that builds the compiler by the digest in that file.
{
  lib,
  stdenv,
  fetchurl,
  autoPatchelfHook,
  llvmPackages_20,
}:
let
  pin = builtins.fromJSON (builtins.readFile ../.config/blood-toolchain.json);
  hosts = {
    aarch64-darwin = "macos-arm64";
    x86_64-linux = "linux-x86_64";
    aarch64-linux = "linux-arm64";
  };
  host = hosts.${stdenv.hostPlatform.system};
  inherit (pin.bootstrap) version;
  source = builtins.fetchGit {
    url = "https://github.com/anomalyco/blood.git";
    rev = pin.commit;
    shallow = true;
  };
  bootstrap = stdenv.mkDerivation {
    pname = "blood-bootstrap";
    inherit version;
    src = fetchurl {
      url = "https://github.com/anomalyco/blood/releases/download/v${version}/blood-${version}-${host}.tar.gz";
      sha256 = pin.bootstrap.archives.${host};
    };
    sourceRoot = ".";
    nativeBuildInputs = lib.optional stdenv.hostPlatform.isLinux autoPatchelfHook;
    dontStrip = true;
    installPhase = ''
      mkdir -p "$out"
      cp -R "$(dirname "$(find . -type f -name blood | head -n 1)")"/. "$out/"
    '';
  };
  clang = if stdenv.hostPlatform.isDarwin then stdenv.cc else llvmPackages_20.clang;
  common = {
    version = builtins.substring 0 10 pin.commit;
    nativeBuildInputs = lib.optional stdenv.hostPlatform.isLinux llvmPackages_20.lld;
    # Left to look, Blood takes a clang without Nix's wrapper, which finds no libc.
    BLOOD_CC = "${clang}/bin/clang";
    dontConfigure = true;
    dontInstall = true;
    dontFixup = true;
    BLOOD_OFFLINE = "1";
  }
  # Blood looks whether its clang is Apple's, and takes none at all where the sandbox keeps it from looking
  # (anomalyco/blood issue 10758). It may see that the file is there, not read or start it. Nix allows this
  # with `sandbox = relaxed`, and a Mac has no sandbox unless asked for.
  // lib.optionalAttrs stdenv.hostPlatform.isDarwin {
    sandboxProfile = ''(allow file-read-metadata (literal "/usr/bin/clang"))'';
  };
  compiler = stdenv.mkDerivation (
    common
    // {
      pname = "blood";
      src = source;
      buildPhase = ''
        runHook preBuild
        export HOME="$TMPDIR" SOURCE_DATE_EPOCH=0 BLOOD_JOBS="$NIX_BUILD_CORES"
        sh tools/stage-bootstrap-ws.sh "$TMPDIR/workspace"
        cd "$TMPDIR/workspace"
        mkdir -p "$out"
        ${bootstrap}/blood build --db "$TMPDIR/db" blood.drive.main -o "$out/blood"
        "$out/blood" build --std-store "$out/std-store"
        runHook postBuild
      '';
    }
  );
  # The oldest systems phux supports, as in tools/src/dev/blood.ts.
  oldest =
    if stdenv.hostPlatform.isDarwin then
      { MACOSX_DEPLOYMENT_TARGET = "14.4"; }
    else
      { BLOOD_CPU = "generic"; };
in
stdenv.mkDerivation (
  common
  // oldest
  // {
    pname = "phux-blood-engine";
    src = ../blood/engine;
    # The sandbox has no network: the packages the engine names by Git commit
    # come from that same commit's source, beside it in one workspace.
    buildPhase = ''
      runHook preBuild
      export HOME="$TMPDIR" BLOOD_JOBS="$NIX_BUILD_CORES"
      workspace="$TMPDIR/workspace"
      mkdir -p "$workspace/pkg/ui"
      cp -R . "$workspace/engine"
      cp -R ${source}/pkg/vt "$workspace/pkg/vt"
      cp -R ${source}/pkg/ui/tokens "$workspace/pkg/ui/tokens"
      chmod -R u+w "$workspace"
      cd "$workspace"
      echo 'Workspace { members: ["engine", "engine/c", "pkg/vt", "pkg/ui/tokens"] }' > workspace.blood
      # What only their own tests use is not here.
      sed -i '/^ *test_deps:/d' pkg/vt/package.blood pkg/ui/tokens/package.blood
      sed -i -E 's|source: \.Git \{.*path: "([^"]+)" \}|source: .Path { path: "../\1" }|' engine/package.blood
      sed -i -E 's|source: \.Git \{.*path: "([^"]+)" \}|source: .Path { path: "../../\1" }|' engine/c/package.blood
      ! grep -F .Git engine/package.blood engine/c/package.blood
      cd engine/c
      mkdir -p "$out/lib" "$out/include/ghostty"
      # The Rust bindings check for the header.
      ${compiler}/blood build . --rt-prefix engine --emit staticlib \
        --emit-header "$out/include/ghostty/vt.h" -o "$out/lib/libghostty-vt.a" < /dev/null
      sh ${../packaging/check-engine-baseline.sh} "$out"
      runHook postBuild
    '';
    # For nix/phux-blood.nix.
    passthru = {
      inherit
        compiler
        source
        common
        oldest
        ;
    };
  }
)
