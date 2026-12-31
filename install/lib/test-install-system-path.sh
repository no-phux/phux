# shellcheck shell=bash
# The system's tools for an installer test, on a machine that has minisign or not.

# DIR: set SYSTEM_PATH to the system's directories without a minisign, which would make the installer
# want a release signature on what the test packs. A test of signatures puts its own minisign before it.
# shellcheck disable=SC2034 # the test that sources this uses it
system_path_without_minisign() {
  SYSTEM_PATH=/usr/bin:/bin
  [[ -e /usr/bin/minisign || -e /bin/minisign ]] || return 0
  mkdir -p "$1"
  # Two calls: where /bin is /usr/bin, one would refuse to link a name twice.
  ln -s /usr/bin/* "$1/"
  ln -sf /bin/* "$1/"
  rm "$1/minisign"
  SYSTEM_PATH="$1"
}
