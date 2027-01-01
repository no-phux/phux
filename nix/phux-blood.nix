# phux, as `nix build`, `nix run` and `nix profile install github:no-phux/phux`
# have it: server, command line and terminal client in Blood, with what only Rust
# can do in phux-edge, which it carries.
#
# The sandbox has no network. Blood's own packages come from the source of the
# pinned compiler (nix/blood-engine.nix), SQLite and Lua as .config pins them,
# and the crates of phux-edge through crane (nix/package.nix).
{
  lib,
  stdenv,
  stdenvNoCC,
  fetchurl,
  unzip,
  darwin,
  llvmPackages_20,
  bun,
  rust,
}:
let
  inherit (builtins.fromJSON (builtins.readFile ../.config/released-phux.json)) version;
  last = version;
in
# Blood publishes no compiler that runs on one.
assert lib.throwIf (stdenv.hostPlatform.system == "x86_64-darwin")
  "there is no phux for an Intel Mac any more. The last one is ${last}: nix profile install github:no-phux/phux/v${last}"
  true;
let
  inherit (rust) edge engine version;
  inherit (engine) compiler source;
  pinned = file: builtins.fromJSON (builtins.readFile file);
  sqlite = fetchurl { inherit (pinned ../.config/sqlite.json) url sha256; };
  lua = fetchurl { inherit (pinned ../.config/lua.json) url sha256; };
  # Those that phux names, and what these need.
  packages = [
    "ansi"
    "fuzzy"
    "html"
    "image"
    "md"
    "regex"
    "toml"
    "ui/tokens"
    "vt"
  ];
  members = lib.concatMapStrings (name: ''"pkg/${name}", '') packages;
  common = engine.common // {
    inherit version;
    src = lib.fileset.toSource {
      root = ../.;
      fileset = lib.fileset.unions [
        ../crates/phux/lua
        ../crates/phux-lua/src
        ../distros
        ../plugins
        (lib.fileset.difference ../blood (
          lib.fileset.unions [
            ../blood/desktop
            ../blood/dev
            ../blood/model
            ../blood/phone
            ../blood/voice
          ]
        ))
      ];
    };
    # It has files of the crates, the plugins and the distros in it, which it finds from where it lies.
    sourceRoot = "source/blood";
    # One workspace of phux's packages and Blood's, where a member is found by its name.
    postPatch = ''
      export HOME="$TMPDIR" BLOOD_JOBS="$NIX_BUILD_CORES"
      unzip -q ${sqlite} -d "$TMPDIR/sqlite"
      cp -R "$TMPDIR"/sqlite/* store/vendor
      mkdir "$TMPDIR/lua"
      tar -xzf ${lua} -C "$TMPDIR/lua"
      cp -R "$TMPDIR"/lua/*/lua-5.1.5 lua/vendor
      mkdir -p pkg/ui
      for name in ${toString packages}; do cp -R "${source}/pkg/$name" "pkg/$name"; done
      chmod -R u+w .
      sed -i 's|^Workspace { members: \[|&${members}"web", |' workspace.blood
      # What only their own tests use is not here.
      find pkg -name package.blood -exec sed -i '/^ *test_deps:/d' {} +
      find . -name package.blood -exec \
        sed -i -E 's|, source: \.Git \{[^}]*\}||; /^ *source: \.Git \{[^}]*\},?$/d' {} +
      rm -f package.lock
      ! grep -rF .Git --include=package.blood .
    '';
  };
  program = stdenv.mkDerivation (
    common
    // engine.oldest
    // {
      pname = "phux-blood-program";
      nativeBuildInputs = common.nativeBuildInputs ++ [ unzip ];
      buildPhase = ''
        runHook preBuild
        mkdir "$out"
        (cd cli && ${compiler}/blood build phux.main --release --symbols -o "$out/phux" </dev/null)
        strip -S "$out/phux"
        runHook postBuild
      '';
    }
  );
  # The client for a browser. Nix's wrapper gives clang options that WebAssembly does not have.
  module = stdenv.mkDerivation (
    common
    // {
      pname = "phux-blood-web";
      nativeBuildInputs = [
        unzip
        llvmPackages_20.lld
      ];
      BLOOD_CC = "${llvmPackages_20.clang-unwrapped}/bin/clang";
      buildPhase = ''
        runHook preBuild
        mkdir "$out"
        ${compiler}/blood build web --target wasm32-unknown-unknown --emit cdylib --release --opt z \
          -o "$out/phux.wasm" </dev/null
        runHook postBuild
      '';
    }
  );
  # The repository's own tools, which make the page and put things into a finished phux.
  tools = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../tools
      ../blood/web/page
      ../clients/rune/assets/fonts
      ../packaging
      ../LICENSE
      ../NOTICE
      ../THIRD-PARTY-NOTICES.md
    ];
  };
in
stdenvNoCC.mkDerivation {
  pname = "phux";
  inherit version;
  src = tools;
  nativeBuildInputs = [ bun ] ++ lib.optional stdenv.hostPlatform.isDarwin darwin.sigtool;
  dontConfigure = true;
  # Nothing may change the program once it has its signature.
  dontFixup = true;
  buildPhase = ''
    runHook preBuild
    export HOME="$TMPDIR"
    install -Dm755 ${program}/phux "$out/bin/phux"
    mkdir page
    cp ${module}/phux.wasm page/phux.wasm
    bun tools/main.ts web-app page page
    bun tools/main.ts blood-carried put edge "$out/bin/phux" ${edge}/bin/phux-edge
    bun tools/main.ts blood-carried put page "$out/bin/phux" page/phux.page
    # One that nobody hands out does not go to what a person already has.
    bun tools/main.ts build-release "$out/bin/phux"
    ${lib.optionalString stdenv.hostPlatform.isDarwin ''codesign --force --sign - "$out/bin/phux"''}
    runHook postBuild
  '';
  installPhase = ''
    runHook preInstall
    install -Dm755 packaging/phux-mcp "$out/bin/phux-mcp"
    patchShebangs "$out/bin/phux-mcp"
    install -Dm644 -t "$out/share/doc/phux" LICENSE NOTICE THIRD-PARTY-NOTICES.md
    runHook postInstall
  '';
  doInstallCheck = true;
  installCheckPhase = ''
    runHook preInstallCheck
    "$out/bin/phux" --version | grep -F ${version}
    "$out/bin/phux" man | grep -q '^\.TH PHUX 1'
    # What it carries is what was built here, and runs.
    bun tools/main.ts blood-carried take edge "$out/bin/phux" "$TMPDIR/phux-edge"
    cmp "$TMPDIR/phux-edge" ${edge}/bin/phux-edge
    "$TMPDIR/phux-edge" --version | grep -F ${version}
    bun tools/main.ts blood-carried take page "$out/bin/phux" "$TMPDIR/phux.page"
    cmp "$TMPDIR/phux.page" page/phux.page
    bash packaging/check-engine-notice.sh "$out/share/doc/phux/THIRD-PARTY-NOTICES.md" "$out/bin/phux"
    "$out/bin/phux-mcp" --help >/dev/null
    runHook postInstallCheck
  '';
  # `nix build .#phux.engine` builds the engine alone.
  passthru = { inherit engine edge program module; };
  meta = rust.meta // {
    platforms = lib.platforms.linux ++ [ "aarch64-darwin" ];
  };
}
