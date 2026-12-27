# The page tests get a browser without making every other Linux lane
# download Chromium. Darwin uses the host's Chrome.
{ pkgs, base }:
base.overrideAttrs (old: {
  nativeBuildInputs =
    old.nativeBuildInputs ++ pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux [ pkgs.chromium ];
})
