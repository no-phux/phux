#!/usr/bin/env bash
# Hosted Ubuntu includes unrelated vendor feeds. Use the distro's signed
# archive for both steps without changing sources or pruning other indexes.
set -euo pipefail
apt_opts=(-o Acquire::Retries=3)
if [[ -f /etc/apt/sources.list.d/ubuntu.sources ]]; then
  apt_opts+=(-o Dir::Etc::sourcelist=sources.list.d/ubuntu.sources
    -o Dir::Etc::sourceparts=- -o APT::Get::List-Cleanup=0)
fi
sudo apt-get "${apt_opts[@]}" update -qq
sudo apt-get "${apt_opts[@]}" install -y -qq --no-install-recommends "$@"
