# phux for a Mac with Apple's chip, as Nix gives it: the published file, which is
# signed. In the sandbox of a Mac the clang for the page of `phux web` can't start
# (blood/SWITCH.md), and a build outside of it would not be one of Nix.
#
# It is the release in .config/released-phux.json, which has its hash.
{
  lib,
  stdenvNoCC,
  fetchurl,
  meta,
}:
let
  pin = builtins.fromJSON (builtins.readFile ../.config/released-phux.json);
  target = "aarch64-apple-darwin";
  name = "phux-v${pin.version}-${target}";
in
stdenvNoCC.mkDerivation {
  pname = "phux";
  inherit (pin) version;
  src = fetchurl {
    url = "https://github.com/no-phux/phux/releases/download/v${pin.version}/${name}.tar.gz";
    sha256 = pin.archives.${target}.archive;
  };
  sourceRoot = name;
  dontConfigure = true;
  dontBuild = true;
  # Nothing may change the program: it has its signature.
  dontFixup = true;
  installPhase = ''
    runHook preInstall
    install -Dm755 -t "$out/bin" phux phux-mcp
    patchShebangs "$out/bin/phux-mcp"
    install -Dm644 -t "$out/share/doc/phux" LICENSE NOTICE THIRD-PARTY-NOTICES.md
    runHook postInstall
  '';
  doInstallCheck = true;
  installCheckPhase = ''
    runHook preInstallCheck
    "$out/bin/phux" --version | grep -F ${pin.version}
    "$out/bin/phux-mcp" --help >/dev/null
    runHook postInstallCheck
  '';
  meta = meta // {
    platforms = [ "aarch64-darwin" ];
    sourceProvenance = [ lib.sourceTypes.binaryNativeCode ];
  };
}
