#!/usr/bin/env bash
# Prints the notices of all crates that are compiled into wgpu-native, as Markdown. Fails when a crate
# has neither a licence file nor a licence whose text is known without one.
#
# usage: notices.sh SOURCE CARGO_ARGUMENT...     (the arguments of the build that say what is in it)
set -euo pipefail
[ "$#" -ge 1 ] || { sed -n '5p' "$0" >&2; exit 2; }
cd "$1"
shift
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
host="$(rustc -vV | sed -n 's/^host: //p')"
cargo metadata --format-version 1 --locked --filter-platform "$host" "$@" >"$work/all.json"
cargo tree --locked --target "$host" --edges normal,no-proc-macro --prefix none --format '{p}' "$@" |
  awk 'NF { sub(/^v/, "", $2); print $1 "\t" $2 }' | sort -u >"$work/used"
jq -r '.packages[] | [.name, .version, .license // "", (.manifest_path | rtrimstr("/Cargo.toml")), (.authors | join(", "))] | @tsv' \
  "$work/all.json" | sort -u >"$work/known"

# Those of a crate, or of the repository that it is a folder of.
texts() {
  local folder=$1 _
  for _ in 1 2 3; do
    find "$folder" -maxdepth 1 -type f \( -iname 'licen[cs]e*' -o -iname 'copying*' -o -iname 'copyright*' -o -iname 'notice*' -o -iname 'unlicense*' \) | sort
    if [ -n "$(find "$folder" -maxdepth 1 -iname 'licen[cs]e*' -print -quit)" ] || [ -e "$folder/.git" ] || [ -e "$folder/.cargo_vcs_info.json" ]; then return; fi
    folder="$(dirname "$folder")"
  done
}

mkdir "$work/text" "$work/crates"
missing=0
while IFS=$'\t' read -r name version; do
  IFS=$'\t' read -r _ _ licence folder authors < <(awk -F'\t' -v n="$name" -v v="$version" '$1 == n && $2 == v' "$work/known")
  : >"$work/own"
  while IFS= read -r file; do
    { echo; tr -d '\r' <"$file"; } >>"$work/own"
  done < <(texts "$folder")
  if [ ! -s "$work/own" ]; then
    # Published without a file. The licence is said in the manifest, and its text is below for others.
    case "$licence" in
      *MIT* | *Apache-2.0* | *Zlib* | CC0-1.0) printf '\nPublished without a licence file, under %s, by %s.\n' "$licence" "${authors:-its authors}" >"$work/own" ;;
      *) echo "notices.sh: $name $version has no licence file ($licence)" >&2; missing=1 ;;
    esac
  fi
  sum="$(sha256sum "$work/own" | cut -c1-64)"
  mv "$work/own" "$work/text/$sum"
  echo "$name $version ($licence)" >>"$work/crates/$sum"
done <"$work/used"
[ "$missing" -eq 0 ]

echo "# Notices of wgpu-native"
echo
echo "\`libwgpu_native.so\` holds wgpu-native, the $(wc -l <"$work/used") crates below, and Rust's standard library, whose notices are"
echo "in RUST-LIBRARY-COPYRIGHT.html beside this file."
for crates in "$work"/crates/*; do
  echo
  echo "## $(paste -sd, "$crates" | sed 's/,/, /g')"
  echo
  echo '````text'
  sed '1{/^$/d}' "$work/text/$(basename "$crates")"
  echo '````'
done
