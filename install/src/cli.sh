
# --- the CLI -----------------------------------------------------------------

LICENSES='README.md LICENSE NOTICE THIRD-PARTY-NOTICES.md LICENSE-MIT LICENSE-APACHE'

# A tarball member under STEM: the directory, a binary, or a license file
# (both the current and the pre-0.36 layout).
cli_member() {
  [ "$2" = "$1" ] || [ "$2" = "$1/" ] && return 0
  for allowed in phux phux-mcp $LICENSES; do
    [ "$2" != "$1/$allowed" ] || return 0
  done
  return 1
}

# GNU stat reads -f as "file system", so try its -c first.
link_count() {
  if stat -c '%h' "$1" >/dev/null 2>&1; then stat -c '%h' "$1"; else stat -f '%l' "$1"; fi
}

# Unpack the verified tarball into the work directory; refuse any member a
# release does not contain, and any link.
unpack_cli() {
  tar -tzf "${work}/${asset_name}" > "${work}/members"
  [ -s "${work}/members" ] || die "the archive is empty"
  while IFS= read -r member; do
    cli_member "$asset_stem" "$member" || die "unexpected archive member: $member"
  done < "${work}/members"
  mkdir "${work}/cli"
  tar -xzf "${work}/${asset_name}" -C "${work}/cli"
  find "${work}/cli" -mindepth 1 -print | while IFS= read -r path; do
    rel="${path#"${work}/cli"/}"
    cli_member "$asset_stem" "$rel" || die "unexpected extracted member: $rel"
    [ ! -L "$path" ] || die "archive member must not be a symlink: $rel"
    [ -d "$path" ] || { [ -f "$path" ] && [ "$(link_count "$path")" = 1 ]; } \
      || die "archive member must be a regular file: $rel"
  done
  for binary in phux phux-mcp; do
    [ -f "${work}/cli/${asset_stem}/${binary}" ] || die "the archive has no ${binary}"
  done
}

# Publish phux and phux-mcp into install_dir by rename, restoring the
# previous pair if anything is interrupted. The backup is a hard link (a copy
# where links fail), never a move: a running server's /proc/<pid>/exe follows
# a moved file into the backup, which is deleted, and `phux upgrade` then
# re-execs a path that is gone. Renaming over the old path leaves it
# "<path> (deleted)", which the server strips back to the new binary.
publish_cli() {
  mkdir -p "$install_dir"
  cli_lock="${install_dir}/.phux-install.lock"
  trap '' HUP INT TERM
  mkdir "$cli_lock" 2>/dev/null \
    || die "another phux install is publishing to ${install_dir}; if none is running, remove ${cli_lock}"
  cli_locked=1
  trap_signals
  cli_publish="$(mktemp -d "${install_dir}/.phux-install.XXXXXX")"
  mkdir "${cli_publish}/backup"
  for binary in phux phux-mcp; do
    target_path="${install_dir}/${binary}"
    if [ -e "$target_path" ] && [ ! -f "$target_path" ] && [ ! -L "$target_path" ]; then
      die "refusing to replace non-file install destination: ${target_path}"
    fi
    cp "${work}/cli/${asset_stem}/${binary}" "${cli_publish}/${binary}"
    chmod 755 "${cli_publish}/${binary}"
  done
  cli_publishing=1
  for binary in phux phux-mcp; do
    target_path="${install_dir}/${binary}"
    if [ -L "$target_path" ]; then
      cp -P "$target_path" "${cli_publish}/backup/${binary}"
    elif [ -e "$target_path" ]; then
      ln "$target_path" "${cli_publish}/backup/${binary}" 2>/dev/null \
        || cp -p "$target_path" "${cli_publish}/backup/${binary}"
    fi
  done
  for binary in phux phux-mcp; do
    # Recorded before the rename, so a signal right after it still rolls back.
    cli_published="$cli_published $binary"
    mv "${cli_publish}/${binary}" "${install_dir}/${binary}"
  done
  cli_publishing=0
  printf '%s\n' "$channel" > "${install_dir}/.phux-channel"
}

rollback_cli() {
  [ "$cli_publishing" -eq 1 ] || return 0
  # Only a published name changed; the others still hold the old binary.
  for binary in $cli_published; do
    backup="${cli_publish}/backup/${binary}"
    # Still the backup's own inode: the rename never happened (GNU mv
    # refuses to move a file onto another link of itself).
    if [ "$backup" -ef "${install_dir}/${binary}" ]; then
      continue
    elif [ -e "$backup" ] || [ -L "$backup" ]; then
      mv -f "$backup" "${install_dir}/${binary}"
    else
      rm -f "${install_dir}/${binary}"
    fi
  done
}

# Append one idempotent PATH line to the profile the user's shell reads, and
# print it. Never fatal: the printed remedy covers a profile it cannot write.
add_to_profile() {
  [ -n "${HOME:-}" ] || return 1
  quoted="$(shell_quote "$1")"
  line="export PATH=${quoted}:\"\$PATH\""
  case "$(basename "${SHELL:-sh}")" in
    fish) profile="${XDG_CONFIG_HOME:-$HOME/.config}/fish/conf.d/phux.fish" line="fish_add_path -g ${quoted}" ;;
    zsh) profile="${ZDOTDIR:-$HOME}/.zshrc" ;;
    # macOS terminals start login shells, which read .bash_profile.
    bash) if [ "$(uname -s)" = Darwin ]; then profile="$HOME/.bash_profile"; else profile="$HOME/.bashrc"; fi ;;
    *) profile="$HOME/.profile" ;;
  esac
  if ! grep -Fqx "$line" "$profile" 2>/dev/null; then
    mkdir -p "$(dirname "$profile")" 2>/dev/null || return 1
    printf '\n# Added by the phux installer\n%s\n' "$line" >> "$profile" 2>/dev/null || return 1
  fi
  printf '%s\n' "$profile"
}

# The installer's last words: that phux is in, and the one thing to do next.
report_path() {
  dir="$(cd "$install_dir" && pwd -P)"
  found="$(command -v phux 2>/dev/null || true)"
  if [ "${found#/}" != "$found" ] && [ "$(cd "$(dirname "$found")" && pwd -P)/phux" = "${dir}/phux" ]; then
    # shellcheck disable=SC2016 # backticks mark the command, not a substitution
    echo 'phux is installed. Run `phux` to start.'
    return
  fi
  on_path=0
  old_ifs="$IFS"
  IFS=:
  set -f
  for entry in $PATH; do
    [ "$(cd "$entry" 2>/dev/null && pwd -P)" != "$dir" ] || on_path=1
  done
  set +f
  IFS="$old_ifs"
  # shellcheck disable=SC2016 # backticks mark a command; the PATH line expands when it runs
  if [ "$on_path" -eq 1 ]; then
    printf 'phux is installed in %s, but %s comes first on PATH. Run %s, or move %s first on PATH.\n' \
      "$(pretty_path "$dir")" "$found" "$(shell_quote "${dir}/phux")" "$(pretty_path "$dir")"
  elif [ "$modify_path" -eq 1 ] && profile="$(add_to_profile "$dir")"; then
    printf 'phux is installed. Open a new terminal and run `phux` (%s now adds it to PATH).\n' "$(pretty_path "$profile")"
  else
    printf 'phux is installed in %s. Add it to PATH with export PATH=%s:"$PATH", then run `phux`.\n' \
      "$(pretty_path "$dir")" "$(shell_quote "$dir")"
  fi
}

# On Linux a plain server is not restarted after a reboot and often ends at
# logout. `phux service install --adopt` runs it as a systemd user unit and
# turns on linger; --adopt never stops a running server, and is a no-op when
# the unit already runs it. Without a terminal to ask on, install: a new
# customer's sessions should survive a reboot without a second command.
offer_service() {
  [ "$service" != 0 ] && [ "$(uname -s)" = Linux ] || return 0
  phux="${install_dir}/phux"
  [ -x "$phux" ] || phux="$(command -v phux 2>/dev/null)" || return 0
  if ! systemctl --user show-environment >/dev/null 2>&1; then
    [ "$service" = ask ] || phux_message warn "no systemd user manager here; the server runs unsupervised"
    return 0
  fi
  if [ "$service" = ask ] && [ -t 2 ] && { : </dev/tty; } 2>/dev/null; then
    printf 'Keep phux sessions running after logout and reboot? (systemd user service) [Y/n] ' >&2
    read -r answer </dev/tty || answer=""
    case "$answer" in
      [Nn]*)
        echo "later: $(shell_quote "$phux") service install --adopt"
        return 0
        ;;
    esac
  fi
  "$phux" service install --adopt \
    || phux_message warn "the server is not supervised; retry with: $(shell_quote "$phux") service install --adopt"
}

# An explicit install replaces a different build of the same package, but
# never hands a newer package back to an older one, even across channels.
older_release() {
  [ "$1" != "$2" ] || return 1
  set -- "${1%%+*}" "${2%%+*}"
  [ "$1" != "$2" ] || return 0
  matches "$1" "$SEMVER" && matches "$2" "$SEMVER" || return 0
  printf '%s.%s\n' "$1" "$2" \
    | awk -F. '{ for (i = 1; i <= 3; i++) if ($i != $(i + 3)) exit !($i < $(i + 3)); exit 1 }'
}

# A server already running an older release keeps running it until it is
# handed over, so do that in place (`phux upgrade`: panes survive). Best
# effort and quiet; on a refusal the old server keeps running.
hand_over_server() {
  phux="${install_dir}/phux"
  [ -x "$phux" ] || return 0
  status="$("$phux" status --json 2>/dev/null </dev/null)" || return 0
  theirs="$(printf '%s\n' "$status" | sed -n 's/^  "server_version": "\([^"]*\)",*$/\1/p')"
  ours="$(printf '%s\n' "$status" | sed -n 's/^  "client_version": "\([^"]*\)",*$/\1/p')"
  [ -n "$theirs" ] && [ -n "$ours" ] || return 0
  if ! older_release "$theirs" "$ours"; then
    # Only a person takes it back, and `phux upgrade` first asks whether the older one can go on with it.
    [ "$theirs" = "$ours" ] \
      || phux_message warn "the running server is ${theirs}, which is newer, and goes on; to take it back to ${ours} with all that runs: $(shell_quote "$phux") upgrade"
    return 0
  fi
  if "$phux" upgrade </dev/null >/dev/null 2>&1; then
    detail ok "handed the running server over from ${theirs} to ${ours}"
  else
    phux_message warn "the running server is still ${theirs}; hand it over with: $(shell_quote "$phux") upgrade"
  fi
}

# Best effort: `man` reads <dir>/../share/man for a <dir> on PATH, so
# `man phux` works once phux does. Only beside an existing share/ (never a
# new ~/share), and a release older than `phux man` writes nothing.
install_man_page() {
  share="$(dirname "$install_dir")/share"
  [ -d "$share" ] && mkdir -p "$share/man/man1" 2>/dev/null || return 0
  if "${install_dir}/phux" man >"$share/man/man1/.phux.1.tmp" 2>/dev/null; then
    mv -f "$share/man/man1/.phux.1.tmp" "$share/man/man1/phux.1"
  else
    rm -f "$share/man/man1/.phux.1.tmp"
  fi
}

# Best effort, like the man page: Tab completion for the login shell, in the
# user directory that shell reads (`phux completion SHELL --install`). No
# startup file is edited; when zsh needs a line in one, say which, once.
install_completions() {
  shell="${SHELL:-}" # unset in a Dockerfile RUN or a cron job, and this script is set -u
  shell="${shell##*/}"
  case "$shell" in bash | zsh | fish) ;; *) return 0 ;; esac
  said="$("${install_dir}/phux" completion "$shell" --install 2>&1 >/dev/null)" || return 0
  case "$said" in *"add this"*) phux_message info "for Tab completion, add this${said##*add this}" ;; esac
}

# Blood builds for macOS 14.4 at the least (tools/src/dev/blood.ts).
require_macos() {
  [ "$target" = aarch64-apple-darwin ] && [ "$(uname -s)" = Darwin ] || return 0
  have="$(sw_vers -productVersion)"
  macos_at_least "$have" 14.4 \
    || die "phux needs macOS 14.4 or newer; this Mac has ${have}. Nothing was installed."
}

# PIN and PIN_SHA256 pin the CLI; empty follows the channel.
install_cli() {
  require_macos
  if [ "$repo" -eq 1 ] && [ "$channel" = stable ] && [ -z "$1" ] && manager="$(repo_manager)"; then
    if [ "$dry_run" -eq 1 ]; then
      printf 'product: phux\nchannel: stable\nrepository: %s %s\ndestination: /usr/bin\n' "$manager" "$REPO_URL"
      return
    fi
    if install_repo "$manager"; then
      [ "$app_wanted" -eq 1 ] || install_dir=/usr/bin
      detail ok "installed phux from the phux $manager repository; $manager keeps it updated"
      return
    fi
    phux_message warn "the $manager repository did not install phux; installing the release archive instead"
  fi
  resolve phux "$target" "$1" "$2"
  name_asset phux "$target"
  if [ "$dry_run" -eq 1 ]; then
    print_plan phux "$install_dir"
    return
  fi
  fetch_verified
  unpack_cli
  publish_cli
  cli_archive=1
  install_man_page
  install_completions
  detail ok "installed phux ${build_id} for ${target} to ${install_dir}"
  if [ "$target" = aarch64-apple-darwin ]; then
    # Best effort, in a subshell so a failure cannot undo the CLI install.
    (install_server_app) || phux_message warn "phux Server.app was not installed; the server runs from ${install_dir}/phux"
  fi
}

# --- phux Server.app (macOS) -------------------------------------------------

# Install the release's signed phux Server.app beside the CLI, into
# ~/Library/Application Support/sh.phux/Server/Versions/<release>
# (v<version>, or <channel>.<commit> on next and blood), point Versions/Current at it, and
# keep only the release Current named before. The server starts through
# Versions/Current so macOS privacy grants survive updates
# (docs/install.md#macos-permissions); phux update does the same.
install_server_app() {
  [ -n "${HOME:-}" ] || die "HOME is not set"
  # After name_asset: the CLI's stem is phux-<release>-<target>, and the
  # bundle's archive sits beside it.
  asset_url="${asset_url%/*}"
  release="${asset_stem#phux-}"
  release="${release%"-${target}"}"
  asset_stem="phux-server-${release}-${target}"
  asset_name="${asset_stem}.tar.gz"
  asset_url="${asset_url}/${asset_name}"
  sidecar_url="${asset_url}.sha256"
  build_sha256=""
  fetch_verified
  tar -tzf "${work}/${asset_name}" > "${work}/server-members" || die "could not read ${asset_name}"
  while IFS= read -r member; do
    case "$member" in
      "$asset_stem" | "$asset_stem/" | "$asset_stem/phux Server.app/"*) ;;
      *) die "unexpected archive member: $member" ;;
    esac
    case "/$member/" in */../* | */./*) die "unexpected archive member: $member" ;; esac
  done < "${work}/server-members"
  server_root="$HOME/Library/Application Support/sh.phux/Server"
  mkdir -p "$server_root/Versions"
  stage="$(mktemp -d "$server_root/.incoming.XXXXXX")"
  trap 'rm -rf "$stage"' EXIT
  tar -xzf "${work}/${asset_name}" -C "$stage"
  app="$stage/$asset_stem/phux Server.app"
  [ -f "$app/Contents/MacOS/phux" ] || die "${asset_name} has no Contents/MacOS/phux"
  [ -z "$(find "$stage" -type l -print -quit)" ] || die "${asset_name} contains a symlink"
  versions="$server_root/Versions"
  # A release already present stays: a running server may be executing it.
  if [ ! -e "$versions/$release/phux Server.app" ]; then
    rm -rf "${versions:?}/$release"
    mkdir "$versions/$release"
    mv "$app" "$versions/$release/phux Server.app"
  fi
  previous="$(readlink "$versions/Current" 2>/dev/null || true)"
  # -n replaces the link itself, not an entry inside the directory it names.
  ln -sfn "$release" "$versions/Current"
  for entry in "$versions"/*; do
    case "${entry##*/}" in
      Current | "$release" | "$previous") ;;
      # A 1.x server is reached only by the program it still runs.
      *) PATH="$PATH:/usr/sbin" lsof -t "$entry/phux Server.app/Contents/MacOS/phux" >/dev/null 2>&1 \
        || rm -rf "$entry" ;;
    esac
  done
  # The server goes back only to a program that nobody else may write, whatever the umask is.
  chmod -R go-w "$versions" 2>/dev/null || :
  chmod go-w "$server_root" "${server_root%/*}" 2>/dev/null || :
  detail ok "installed phux Server.app ${build_id} to ${versions}/Current"
}
