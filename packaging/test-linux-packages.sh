#!/usr/bin/env bash
# Rehearse the Linux package repositories end to end, in containers, with a
# throwaway key: package two real releases, serve the older one, install it
# with scripts/install.sh on fresh Ubuntu and Fedora, publish the newer one,
# and check `apt-get upgrade` and `dnf upgrade` pick it up. After each single
# file of that publish apt must still install, and dnf while its index and signature match. Then build and
# install the AUR phux-bin PKGBUILD for the newer one on Arch.
#
#   bash packaging/test-linux-packages.sh [<old tag> <new tag>]
#
# Needs docker (or podman as docker) and gh. Not a CI lane: it pulls images
# and two releases. docs/releasing.md#linux-packages says when to run it.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
old="${1:-v0.148.0}"
new="${2:-v0.149.0}"
TMP="$(mktemp -d)"
net="phux-pkg-$$"
cleanup() {
  docker rm -f "$net-pkgs" "$net-ubuntu" "$net-fedora" >/dev/null 2>&1 || true
  docker network rm "$net" >/dev/null 2>&1 || true
  # The containers write as root.
  docker run --rm -v "$TMP:/w" ubuntu:24.04 sh -c 'rm -rf /w/*' >/dev/null 2>&1 || true
  rm -rf "$TMP"
}
trap cleanup EXIT
fail() { echo "FAIL: $*" >&2; exit 1; }

mkdir -p "$TMP/dist" "$TMP/public/repodata"
for tag in "$old" "$new"; do
  gh release download "$tag" --repo no-phux/phux --dir "$TMP/dist" --clobber \
    --pattern "phux-$tag-*-unknown-linux-gnu.tar.gz*"
done

# Nothing here runs the installer on this host, but nothing may touch its HOME.
export DOCKER_CONFIG="${DOCKER_CONFIG:-$HOME/.docker}"
export HOME="$TMP/home"
docker network create "$net" >/dev/null
docker run -d --name "$net-pkgs" --network "$net" --network-alias pkgs -v "$TMP:/w" \
  python:3.13-alpine python -m http.server -d /w/public 8000 >/dev/null

# The builder makes a throwaway key shaped like the real one (a certify-only
# primary and a signing subkey, CI holding only the subkey), the packages,
# and the site, through the same scripts release.yml runs.
builder() {
  docker run --rm --network "$net" -v "$TMP:/w" -v "$ROOT:/src:ro" -e "STEP=$1" -e "OLD=$old" -e "NEW=$new" ubuntu:24.04 bash -euc '
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -qq && apt-get install -y -qq apt-utils createrepo-c gnupg rpm curl ca-certificates xz-utils >/dev/null
    export GNUPGHOME=/w/gnupg
    if [ ! -d "$GNUPGHOME" ]; then
      mkdir -m 700 "$GNUPGHOME"
      gpg --batch --quiet --passphrase "" --quick-gen-key "phux test key" rsa3072 cert never
      fpr=$(gpg --list-keys --with-colons | awk -F: "\$1 == \"fpr\" { print \$10; exit }")
      gpg --batch --quiet --passphrase "" --quick-add-key "$fpr" rsa3072 sign never
      gpg --armor --export > /w/test.asc
      sub=$(gpg --list-keys --with-colons | awk -F: "\$1 == \"fpr\" { n++ } n == 2 { print \$10; exit }")
      gpg --batch --armor --export-secret-subkeys "$sub!" > /w/test-secret.asc
    fi
    export PHUX_PACKAGES_GPG_KEY="$(cat /w/test-secret.asc)" PHUX_PACKAGES_PUBLIC_KEY=/w/test.asc
    export PHUX_PACKAGES_URL=http://pkgs:8000
    for tag in $OLD $([ "$STEP" = new ] && echo $NEW); do
      [ -d /w/pkgs/$tag ] && continue
      mkdir -p /w/pkgs/$tag && cp /w/dist/phux-$tag-*.tar.gz /w/pkgs/$tag/
      bash /src/packaging/pack-linux-packages.sh $tag /w/pkgs/$tag >/dev/null
      rm /w/pkgs/$tag/*.tar.gz /w/pkgs/$tag/*.sha256
    done
    rpm --import /w/test.asc && rpm -K /w/pkgs/*/*.rpm | grep -v "digests signatures OK" && exit 1
    bash /src/packaging/build-package-repo.sh /w/site /w/pkgs
    chmod -R a+rwX /w/site /w/public
  '
  cp -R "$TMP"/site/v* "$TMP/public/"
}
# Each file of the new metadata, as the publish puts it out: away for a moment, then there.
publish() {
  local file
  while read -r file; do
    rm -f "$TMP/public/repodata/$file"
    "$@" "without $file"
    cp "$TMP/site/repodata/$file" "$TMP/public/repodata/$file"
    "$@" "$file"
  done < <(bash "$ROOT/packaging/publish-package-repo.sh" --order "$TMP/site")
}
builder old
publish true
# install.sh with the throwaway key in place of packaging/phux.asc.
awk -v keyfile="$TMP/test.asc" '
  /^  cat <<.KEY.$/ { print; while ((getline line < keyfile) > 0) print line; skip = 1; next }
  skip && /^KEY$/ { skip = 0 }
  !skip { print }
' "$ROOT/scripts/install.sh" >"$TMP/install.sh"

want_old="${old#v}" want_new="${new#v}"
docker run -d --name "$net-ubuntu" --network "$net" -v "$TMP:/w:ro" ubuntu:22.04 sleep infinity >/dev/null
docker run -d --name "$net-fedora" --network "$net" -v "$TMP:/w:ro" fedora:43 sleep infinity >/dev/null
on() { docker exec -e PHUX_REPO_URL=http://pkgs:8000 -e PHUX_NO_SERVICE=1 "$net-$1" sh -c "$2"; }
on ubuntu 'sh /w/install.sh' || fail "install.sh on Ubuntu"
on fedora 'sh /w/install.sh' || fail "install.sh on Fedora"
[[ "$(on ubuntu 'dpkg -S /usr/bin/phux')" == phux:* ]] || fail "apt did not install /usr/bin/phux"
for host in ubuntu fedora; do
  [[ "$(on "$host" 'phux --version')" == *" $want_old"* ]] || fail "$host did not install $old"
done

builder new
apt_sees() {
  on ubuntu 'rm -rf /var/lib/apt/lists/*pkgs* && apt-get update -qq -o Dir::Etc::sourcelist=sources.list.d/phux.list \
    -o Dir::Etc::sourceparts=- -o APT::Get::List-Cleanup=0 && ls /var/lib/apt/lists/*pkgs*Packages*'
}
dnf_sees() { on fedora 'dnf clean all -q && dnf --repo=phux repoquery phux | grep -q ^phux'; }
installs() {
  apt_sees >/dev/null 2>&1 || fail "apt, at: $*"
  case "$*" in
    # The check itself: nobody sees a repository without an index.
    "without repomd.xml") ! dnf_sees >/dev/null 2>&1 || fail "dnf sees what is not there" ;;
    repomd.xml | "without repomd.xml.asc") ;;
    *) dnf_sees >/dev/null 2>&1 || fail "dnf, at: $*" ;;
  esac
  echo "ok  $*"
}
publish installs
on ubuntu 'apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get upgrade -y -qq' >/dev/null || fail "apt upgrade"
# The hour metadata_expire allows, passed.
on fedora 'dnf clean expire-cache -q && dnf upgrade -y -q' >/dev/null || fail "dnf upgrade"
for host in ubuntu fedora; do
  [[ "$(on "$host" 'phux --version')" == *" $want_new"* ]] || fail "$host did not upgrade to $new"
  on "$host" 'phux-mcp --help >/dev/null' || fail "$host phux-mcp does not run"
done
# Tab works on the first shell: the packages ship the completion scripts.
on ubuntu 'dpkg -L phux' >"$TMP/deb.list"
on fedora 'rpm -ql phux' >"$TMP/rpm.list"
for path in /usr/share/bash-completion/completions/phux /usr/share/fish/vendor_completions.d/phux.fish; do
  grep -qx "$path" "$TMP/deb.list" || fail "the .deb does not ship $path"
  grep -qx "$path" "$TMP/rpm.list" || fail "the .rpm does not ship $path"
done
grep -qx /usr/share/zsh/vendor-completions/_phux "$TMP/deb.list" || fail "the .deb does not ship zsh completion"
grep -qx /usr/share/zsh/site-functions/_phux "$TMP/rpm.list" || fail "the .rpm does not ship zsh completion"

# makepkg refuses root, and Arch publishes x86_64 images only.
bash "$ROOT/packaging/aur-pkgbuild.sh" "$new" "$TMP/dist" "$TMP/aur"
arch="$(docker run --rm --platform linux/amd64 -v "$TMP/aur:/aur:ro" archlinux:base-devel bash -euc '
  useradd -m builder && cp -r /aur /home/builder/phux-bin && chown -R builder /home/builder/phux-bin
  cd /home/builder/phux-bin
  su builder -c "makepkg --printsrcinfo" | diff -u .SRCINFO - || { echo ".SRCINFO drifted from makepkg" >&2; exit 1; }
  su builder -c "makepkg --noconfirm" >/dev/null
  pacman -U --noconfirm ./phux-bin-*.pkg.tar.zst >/dev/null
  phux --version
  test -s /usr/share/bash-completion/completions/phux
  test -s /usr/share/zsh/site-functions/_phux
  test -s /usr/share/fish/vendor_completions.d/phux.fish
  pacman -Qo /usr/bin/phux
')" || true
[[ "$arch" == *"owned by phux-bin"* ]] || fail "the AUR PKGBUILD did not build and install on Arch"
echo "ok: install.sh added the repositories; apt and dnf upgraded $old to $new with completions; phux-bin built on Arch"
