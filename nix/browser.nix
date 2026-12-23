# Browser CI gets a browser matched to chromedriver without making
# every native Linux lane download Chromium. Darwin uses host Chrome
# and an explicitly matching driver (see docs/development.md).
{ pkgs, base }:
base.overrideAttrs (old: {
  nativeBuildInputs =
    old.nativeBuildInputs ++ pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux [ pkgs.chromium ];
})
