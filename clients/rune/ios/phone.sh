#!/usr/bin/env bash
# Put a main build of the phux app on the registered iPhone (ios/DELIVERY.md):
# build it, sign it, publish it to the permanent /scheduled/ page and install
# it in place over the phone's existing pairing. Bash 3.2: launchd runs it.
#
#   phone.sh                  newest main whose ci passed
#   phone.sh local            test origin/main on this Mac, then deliver it
#   phone.sh --rev REV        that qualified main revision (REV: main, a SHA)
#   phone.sh watch            one watcher pass: the same, only when main moved
#   phone.sh install-watch [MINUTES] | uninstall-watch
#                             the watcher and the page's server, as LaunchAgents
#
# Never uninstalls, re-pairs, downgrades or launches the app; a phone it
# cannot reach keeps the build on the page and gets it on a later pass.
set -euo pipefail

# launchd may inherit a PATH captured inside Nix without IN_NIX_SHELL.
# Select native host tools before Cargo must compile the xtask itself.
native_environment() {
    local here name
    here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
    apple_env="$here/../../../dev/lib/apple-toolchain-env.sh"
    [[ -f "$apple_env" ]] || apple_env="$here/apple-toolchain-env.sh"
    phone_versions="$here/phone-version.py"
    PATH="/usr/bin:/bin:/usr/sbin:/sbin:$HOME/.local/share/mise/shims:$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin"
    export PATH
    unset IN_NIX_SHELL RUSTFLAGS CARGO_ENCODED_RUSTFLAGS RUSTC RUSTDOC
    unset RUSTC_WRAPPER RUSTC_WORKSPACE_WRAPPER RUSTUP_TOOLCHAIN CARGO_TARGET_DIR
    for name in "${!PHUX_@}" "${!CARGO_TARGET_@}"; do unset "$name"; done
    # Shared with the native builder: clears SDK/compiler/linker overrides.
    # shellcheck source=dev/lib/apple-toolchain-env.sh
    source "$apple_env"
}
native_environment

config="${RUNE_PHONE_CONFIG:-$HOME/.config/phux/phone.json}"
home="${RUNE_PHONE_HOME:-$HOME/.local/state/phux-phone}"
repo="${RUNE_PHONE_REPO:-$(command git -C "$(dirname "$0")" rev-parse --path-format=absolute --git-common-dir)}"
label=sh.phux.rune-phone
site_label=sh.phux.rune-phone-site
# The page's root; each published build is a child of its scheduled/.
site_root="$home/site"
site="$site_root/scheduled"
bundle=sh.phux.rune.ios
# What the app is built from: a main commit touching none of these makes no
# new build (its build number alone would differ).
sources=(clients/rune crates Cargo.toml Cargo.lock rust-toolchain.toml)

log() { printf '%s phone: %s\n' "$(date '+%Y-%m-%dT%H:%M:%S%z')" "$*"; }
die() { log "$*"; exit 1; }
git() { command git -C "$repo" "$@"; }

# A field of the private configuration, read as data (never sourced).
field() { jq -er --arg k "$1" '.[$k] | select(type == "string" and . != "")' "$config"; }

load_config() {
    [[ -f "$config" ]] || die "no configuration at $config (ios/DELIVERY.md)"
    jq -e '.schema == 1' "$config" >/dev/null || die "$config: schema must be 1"
    jq -e '.enabled == true' "$config" >/dev/null || { log "delivery disabled in $config"; exit 0; }
    local need="needs device_udid, profile, identity and base_url"
    udid="$(field device_udid)" || die "$config $need"
    profile="$(field profile)" || die "$config $need"
    identity="$(field identity)" || die "$config $need"
    base="$(field base_url)" || die "$config $need"
    keychain="$(field keychain || true)"
    port="$(jq -r '.port // 18464' "$config")"
    local_watch="$(jq -r 'if has("local_qualification") then .local_qualification | select(type == "boolean") else false end' "$config")"
    [[ -n "$local_watch" ]] || die "local_qualification must be boolean"
    [[ "$base" == https://*/scheduled/ ]] || die "base_url must be https and end in /scheduled/"
    [[ "$port" =~ ^[0-9]+$ ]] || die "port must be a number"
    [[ -f "$profile" ]] || die "profile is missing"
    mkdir -p "$site"
}

# Successful main pushes, newest first.
green_candidates() {
    local slug ci_json mac_json
    slug="$(git remote get-url origin | sed -E 's#^.*github\.com[:/]##; s#\.git$##')"
    ci_json="$(gh run list -R "$slug" --workflow ci.yml --branch main --event push -L 40 \
        --json headSha,conclusion)"
    mac_json="$(gh run list -R "$slug" --workflow rune-macos.yml --branch main --event push -L 40 \
        --json headSha,conclusion)"
    jq -rn --argjson ci "$ci_json" --argjson mac "$mac_json" '
        ($mac | map(select(.conclusion == "success") | .headSha) | unique) as $ok_mac
        | $ci | map(select(.conclusion == "success") | .headSha)
        | reduce .[] as $s ([]; if (index($s) == null) and ($ok_mac | index($s) != null) then . + [$s] else . end)
        | .[]
    '
}

newest_green() {
    green_candidates | sed -n 1p # `head` can leave early, an error with pipefail
}

# "VERSION BUILD" installed on the phone; empty when it cannot be reached.
installed() {
    local out="$home/apps.json"
    rm -f "$out"
    xcrun devicectl device info apps --device "$udid" --bundle-id "$bundle" \
        --include-all-apps --timeout 30 --json-output "$out" >/dev/null 2>&1 || return 0
    jq -r '.result.apps[0] // empty | "\(.version) \(.bundleVersion)"' "$out"
}

# Both installed version axes must be older/equal, with at least one older.
update_state() {
    python3 "$phone_versions" "$version" "$build" "${1% *}" "${1#* }"
}

# The source-derived build number (ios/DELIVERY.md): rises along main.
build_number() {
    local n
    n="$(git rev-list --count "$1")"
    echo "$((1 + n / 10000)).$(((n / 100) % 100)).$((n % 100))"
}

# The Rune crate's version at $1: the app's marketing version.
marketing() {
    local v
    v="$(git show "$1:clients/rune/Cargo.toml" | sed -n 's/^version = "\(.*\)"$/\1/p' | head -1)"
    [[ -n "$v" ]] || die "no Rune version at $1"
    echo "$v"
}

# Cargo may place binaries in a shared cache outside the checkout.
binary() {
    cargo build --locked -p "$1" --message-format=json-render-diagnostics |
        jq -r --arg name "$1" 'select(.reason == "compiler-artifact" and .target.name == $name and .executable != null) | .executable'
}

local_proof() (
    local evidence="$home/qualification" server transport
    cd "$1" || exit 1
    # The server, host tests and simulator share this Mac with release builds.
    export CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0
    server="$(binary phux)" || exit 1
    # The cache can evict the server while the simulator builds.
    cp -f "$server" "$evidence/phux" || exit 1
    cd clients/rune || exit 1
    cargo test --locked --package phux-rune-ios || exit 1
    cargo xtask ios build --target simulator --out "$evidence/simulator" || exit 1
    for transport in quic wss; do
        cargo xtask ios qualify --app "$evidence/simulator/Phux Rune.app" \
            --phux "$evidence/phux" --transport "$transport" --out "$evidence/$transport" || exit 1
    done
)

require_clean() {
    local status
    status="$(command git -C "$1" status --porcelain)" || die "cannot inspect phone checkout"
    [[ -z "$status" ]] || die "phone source worktree is dirty"
}

qualify_local() {
    git merge-base --is-ancestor "$rev" origin/main || die "local delivery requires a main commit"
    [[ "$(cat "$home/qualification/passed" 2>/dev/null)" != "$rev" ]] || return 0
    log "qualifying $short locally (phone tests, QUIC and WSS)"
    command rm -rf "${home:?}/qualification"
    mkdir "$home/qualification"
    local_proof "$1" >"$home/qualification/run.log" 2>&1 ||
        die "local qualification failed: $home/qualification/run.log"
    [[ "$(command git -C "$1" rev-parse HEAD)" == "$rev" ]] || die "phone checkout changed during qualification"
    require_clean "$1"
    echo "$rev" >"$home/qualification/passed"
}

# A green CI aggregate alone is not native input/lifecycle qualification.
qualify_source() {
    local src="${RUNE_PHONE_SRC:-$home/src}" slug
    # Older revisions shipped a CI-only ci-green. Never run that weaker
    # historical policy; this main commit introduced exact native receipts.
    git merge-base --is-ancestor d3d29f831c3d692ea7dca21f6fd0c7044ff8948f "$rev" ||
        die "historical revisions without strict native qualification are unsupported"
    if [[ -e "$src/.git" ]]; then
        [[ -f "$src/.git" && "$(command git -C "$src" rev-parse --path-format=absolute --git-common-dir)" == "$(git rev-parse --path-format=absolute --git-common-dir)" ]] ||
            die "phone source must be a linked worktree of the configured repository"
        command git -C "$src" symbolic-ref -q HEAD >/dev/null && die "phone source must be detached"
        require_clean "$src"
        command git -C "$src" checkout -q --detach "$rev" || die "cannot check out phone source"
    else
        git worktree add -q --detach "$src" "$rev" || die "cannot create phone source worktree"
    fi
    if [[ "${local_mode:-}" == true ]]; then
        qualify_local "$src"
        return
    fi
    slug="$(git remote get-url origin | sed -E 's#^.*github\.com[:/]##; s#\.git$##')"
    (cd "$src" && GITHUB_REPOSITORY="$slug" bun tools/main.ts ci-green "$rev") ||
        die "$short is not yet qualified by exact-source CI and native proof"
}

# Build, sign and publish $rev; leaves the signed bundle in $out.
make_build() {
    local src="${RUNE_PHONE_SRC:-$home/src}" stage child ipa sum served
    command rm -rf "$out" && mkdir -p "$out"
    log "building $short $version ($build)"
    (umask 022; cd "$src/clients/rune" && cargo xtask ios build --target device --release \
        --build-number "$build" --out "$out/build") >"$out/build.log" 2>&1 ||
        die "build failed: $out/build.log"
    jq -e --arg rev "$rev" '.revision == $rev and .target == "aarch64-apple-ios" and .profile == "release"' \
        "$out/build/build.json" >/dev/null || die "unexpected device build identity"
    plutil -insert PhuxRuneSourceRevision -string "$rev" "$out/build/Phux Rune.app/Info.plist"
    child="$short-$version-$build-$(date -u +%Y%m%dT%H%M%SZ)"
    # fs::copy preserves the profile's private mode; stage a public bundle
    # resource without changing the protected original or signed files.
    cp "$profile" "$out/profile.mobileprovision"
    chmod 644 "$out/profile.mobileprovision"
    (umask 022; cd "$src/clients/rune" && cargo xtask ios package-ota --app "$out/build/Phux Rune.app" \
        --profile "$out/profile.mobileprovision" --identity "$identity" ${keychain:+--keychain "$keychain"} \
        --device-udid "$udid" --base-url "$base$child/" --out "$out/ota") >"$out/package.log" 2>&1 ||
        die "signing failed: $out/package.log"
    # Publish whole or not at all: the page never sees a partial build.
    stage="$site/.$child.partial"
    command rm -rf "$stage"
    cp -R "$out/ota/site" "$stage" && chmod -R go+rX "$stage" && mv "$stage" "$site/$child"
    ipa="$out/ota/site/PhuxRune.ipa"
    sum="$(shasum -a 256 "$ipa" | cut -d' ' -f1)"
    served="$(curl -fsS --max-time 300 "$base$child/PhuxRune.ipa" | shasum -a 256 | cut -d' ' -f1)" || true
    [[ "$served" == "$sum" ]] || die "published $base$child/ but its IPA does not download intact"
    echo "$rev" >"$out/rev"
    echo "$rev" >"$home/built"
    log "published $version ($build) at $base"
    # The page shows the newest; keep two behind it for a phone mid-download.
    # shellcheck disable=SC2012 # names are hex, versions and timestamps
    ls -t "$site" | tail -n +4 | while read -r old; do command rm -rf "${site:?}/$old"; done
}

# Install the signed bundle when the phone is reachable and older.
install() {
    local now after
    now="$(installed)"
    if [[ -z "$now" ]]; then
        [[ -n "${quiet:-}" ]] || log "phone not reachable; $version ($build) waits on the page: $base"
        return 0
    fi
    if [[ "$(update_state "$now")" != older ]]; then
        [[ -n "${quiet:-}" ]] || log "phone does not need a safe update: $now"
        return 0
    fi
    qualify_source
    /usr/bin/codesign --verify --strict --deep "$out/ota/Payload/Phux Rune.app" ||
        die "signed app no longer verifies"
    log "installing $version ($build) over ${now% *} (${now#* })"
    xcrun devicectl device install app --device "$udid" "$out/ota/Payload/Phux Rune.app" \
        --timeout 120 >"$out/install.log" 2>&1 || {
        log "install did not finish ($out/install.log); the page has it: $base"
        return 0
    }
    after="$(installed)"
    [[ "$after" == "$version $build" ]] || die "installed, but the phone reports '${after:-nothing}'"
    jq -n --arg rev "$rev" --arg v "$version" --arg b "$build" --arg at "$(date -u +%FT%TZ)" \
        '{schema: 1, source: $rev, version: $v, build: $b, verified_at: $at}' >"$home/installed.json"
    log "phone now runs $version ($build), $short"
}

deliver() {
    rev="$(git rev-parse --verify "$1^{commit}")"
    short="${rev:0:12}"
    version="$(marketing "$rev")"
    build="$(build_number "$rev")"
    out="$home/out/$short"
    if [[ "$(cat "$out/rev" 2>/dev/null)" != "$rev" ]]; then
        local now
        now="$(installed)"
        if [[ -n "$now" ]] && [[ "$(update_state "$now")" != older ]]; then
            log "phone does not need a safe update: $now; nothing to build for $short"
            return 0
        fi
        qualify_source
        make_build
        # Keep the newest three signed builds for retries.
        # shellcheck disable=SC2012 # names are short hex
        ls -t "$home/out" | tail -n +4 | while read -r old; do command rm -rf "${home:?}/out/$old"; done
    fi
    install
    echo "$rev" >"$home/delivered"
}

local_delivery() {
    local local_mode=true tip built
    git fetch -q origin main || die "cannot fetch main"
    tip="$(git rev-parse --verify origin/main)"
    built="$(cat "$home/built" 2>/dev/null || true)"
    [[ -z "$built" ]] || git merge-base --is-ancestor "$built" "$tip" || die "refusing to go backwards"
    if [[ -n "$built" && "$(cat "$home/out/${built:0:12}/rev" 2>/dev/null)" == "$built" ]] &&
        git diff --quiet "$built" "$tip" -- "${sources[@]}"; then
        # Reuse the signed build on unchanged ticks; retry a returning phone.
        quiet=1 deliver "$built"
        return
    fi
    deliver "$tip"
}

watch() {
    local candidates first last built sha
    last="$(cat "$home/delivered" 2>/dev/null || true)"
    candidates="$(green_candidates)" || die "cannot read main's ci/rune-macos runs"
    first="${candidates%%$'\n'*}"
    if [[ -z "$first" ]]; then
        log "no commit with green ci and rune-macos in the last 40 runs"
    elif [[ "$first" != "$last" ]]; then
        git fetch -q origin main
        while IFS= read -r sha; do
            [[ -n "$sha" ]] || continue
            # Only forward: a manual --rev may already have delivered past sha.
            if [[ -n "$last" ]] && git merge-base --is-ancestor "$sha" "$last" 2>/dev/null; then
                break
            fi
            if [[ -n "$last" ]] && git merge-base --is-ancestor "$last" "$sha" 2>/dev/null &&
                git diff --quiet "$last" "$sha" -- "${sources[@]}"; then
                # No app source changes since last; record tip if it is the newest.
                [[ "$sha" == "$first" ]] && echo "$sha" >"$home/delivered"
                break
            fi
            # Skip cheap docs-only runs that lack full native receipt; keep
            # walking to the newest commit that passes strict ci-green.
            if (rev="$sha" short="${sha:0:12}" qualify_source) >/dev/null 2>&1; then
                deliver "$sha"
                return 0
            fi
        done <<< "$candidates"
    fi
    # Nothing new to build: install the last build once the phone is back.
    built="$(cat "$home/built" 2>/dev/null || true)"
    [[ -n "$built" ]] || return 0
    rev="$built" short="${built:0:12}" out="$home/out/${built:0:12}"
    [[ -f "$out/rev" ]] || return 0
    version="$(marketing "$rev")"
    build="$(build_number "$rev")"
    quiet=1 install
}

# A LaunchAgent $1 running the rest: kept alive, or every $2 minutes.
agent() {
    local name="$1" every="$2" plist="$HOME/Library/LaunchAgents/$1.plist" arg args="" when
    shift 2
    for arg in "$@"; do args="$args<string>$arg</string>"; done
    if [[ "$every" == keep ]]; then
        when="<key>KeepAlive</key><true/>"
    else
        when="<key>StartInterval</key><integer>$((every * 60))</integer>"
    fi
    cat >"$plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>$name</string>
  <key>ProgramArguments</key><array>$args</array>
  <key>EnvironmentVariables</key><dict>
    <key>PATH</key><string>$PATH</string>
    <key>RUNE_PHONE_CONFIG</key><string>$config</string>
    <key>RUNE_PHONE_HOME</key><string>$home</string>
    <key>RUNE_PHONE_REPO</key><string>$repo</string>
    <key>RUNE_PHONE_SRC</key><string>${RUNE_PHONE_SRC:-$home/src}</string>
  </dict>
  $when
  <key>RunAtLoad</key><true/>
  <key>StandardOutPath</key><string>$home/$name.log</string>
  <key>StandardErrorPath</key><string>$home/$name.log</string>
</dict></plist>
EOF
    launchctl bootout "gui/$(id -u)/$name" 2>/dev/null || true
    launchctl bootstrap "gui/$(id -u)" "$plist"
}

install_watch() {
    local minutes="${1:-2}" src="${RUNE_PHONE_SRC:-$home/src}"
    local ota
    [[ "$src" == /* ]] || die "RUNE_PHONE_SRC must be an absolute path"
    [[ "$minutes" =~ ^[0-9]+$ ]] || die "MINUTES must be a number"
    load_config
    mkdir -p "$home/bin"
    ota="$(cd "$(dirname "$0")/.." && binary xtask)" || die "cannot build xtask"
    [[ -x "$ota" ]] || die "cannot locate xtask"
    [[ ! -d "$home/lock" ]] || die "delivery in progress; leave the watcher running"
    cp "$ota" "$home/bin/xtask.new" && mv -f "$home/bin/xtask.new" "$home/bin/xtask"
    cp "$apple_env" "$home/bin/apple-toolchain-env.sh"
    cp "$phone_versions" "$home/bin/phone-version.py"
    cp "$0" "$home/bin/phone.sh" && chmod 755 "$home/bin/phone.sh"
    agent "$site_label" keep "$home/bin/xtask" ios serve-ota --directory "$site_root" \
        --base-url "${base%scheduled/}" --port "$port"
    agent "$label" "$minutes" /bin/bash "$home/bin/phone.sh" watch
    log "serving $base and watching main every $minutes minutes; logs in $home"
}

uninstall_watch() {
    local name
    for name in "$label" "$site_label"; do
        launchctl bootout "gui/$(id -u)/$name" 2>/dev/null || true
        command rm -f "$HOME/Library/LaunchAgents/$name.plist"
    done
    log "stopped watching and serving; the page is offline"
}

main() {
    local local_mode=false
    # Signing inputs, app containers and logs stay outside the served site.
    umask 077
    mkdir -p "$home/out"
    case "${1:-}" in
        install-watch) install_watch "${2:-}"; return ;;
        uninstall-watch) uninstall_watch; return ;;
        -h | --help) sed -n '2,14p' "$0"; return ;;
    esac
    load_config
    # One delivery at a time: a manual run and the watcher share the phone.
    local lock="$home/lock"
    if ! mkdir "$lock" 2>/dev/null; then
        if kill -0 "$(cat "$lock/pid" 2>/dev/null || echo 0)" 2>/dev/null; then
            log "another delivery is running"
            return 0
        fi
        command rm -rf "$lock" && mkdir "$lock"
    fi
    echo $$ >"$lock/pid"
    trap 'command rm -rf "$home/lock"' EXIT
    case "${1:-}" in
        local) local_delivery ;;
        watch)
            if [[ "$local_watch" == true ]]; then local_delivery; else watch; fi ;;
        --rev)
            git fetch -q origin main
            local want="${2:?--rev needs a revision}"
            [[ "$want" == main ]] && want=origin/main
            deliver "$want" ;;
        "")
            git fetch -q origin main
            local green
            green="$(newest_green)" || die "cannot read main's ci runs"
            deliver "${green:?no green main in the last 40 runs}" ;;
        *) sed -n '2,13p' "$0"; exit 2 ;;
    esac
}

main "$@"
