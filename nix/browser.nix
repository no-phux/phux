# The page tests get a browser, and ffmpeg to make a film, without making every other Linux lane
# download them. Darwin uses the host's Chrome.
{ pkgs, base }:
base.overrideAttrs (old: {
  nativeBuildInputs =
    old.nativeBuildInputs
    ++ [ pkgs.ffmpeg-headless ]
    ++ pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux [ pkgs.chromium ];
})
