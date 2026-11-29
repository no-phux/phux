#!/usr/bin/env bash
# Sourced by both mobile builders after parsing --out. OUT points to the
# staging directory until publication; the previous set can be restored on exit.

stage_artifacts() {
    local parent name
    case "$OUT" in /*) ;; *) OUT="$INVOKE_CWD/$OUT" ;; esac
    parent="$(dirname -- "$OUT")"
    name="$(basename -- "$OUT")"
    mkdir -p "$parent"
    parent="$(CDPATH='' cd -- "$parent" && pwd)"
    DEST="$parent/$name"
    STAGE="$(mktemp -d "$parent/.${name}.staging.XXXXXX")"
    PREVIOUS=""
    OUT="$STAGE"
}

cleanup_artifacts() {
    [[ -z "$STAGE" ]] || rm -rf "$STAGE"
    if [[ -n "$PREVIOUS" && ! -e "$DEST" ]]; then
        mv "$PREVIOUS" "$DEST"
    fi
}

publish_artifacts() {
    if [[ -e "$DEST" ]]; then
        PREVIOUS="${DEST}.previous.$$"
        rm -rf "$PREVIOUS"
        mv "$DEST" "$PREVIOUS"
    fi
    mv "$STAGE" "$DEST"
    STAGE=""
    rm -rf "$PREVIOUS"
    PREVIOUS=""
    OUT="$DEST"
}

die() { phux_error "$*"; exit 1; }
step() { phux_info "$*"; }

cargo_target_dir() {
    local metadata target
    metadata="$(cargo metadata --locked --format-version 1)" || return
    target="$(jq -r .target_directory <<<"$metadata")" || return
    [[ -n "$target" && "$target" != null ]] || die "cargo metadata reported no target directory"
    printf '%s\n' "$target"
}

write_design_exports() {
    step "writing the design exports"
    bun tools/main.ts design-gen --check --mobile-out "$OUT/design"
    [[ -s "$OUT/design/manifest.json" ]] || die "design-gen wrote no design/manifest.json"
}
