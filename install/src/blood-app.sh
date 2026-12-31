# --- the Phux Blood app -------------------------------------------------------

# The desktop app. A numbered release has it beside the CLI. On the blood channel
# the manifest names its commit, which is often another one than the CLI's: it is
# published after the CLI, and only when it changed. The 1.x app stays as it is and
# keeps opening phux:// links until the person says otherwise in Phux Blood.
# `phux update` brings newer ones (its phux-build file says which one it is).

# PROGRAM SAID: what this Linux lacks to run it, with the command that installs it. SAID names one library at most.
blood_lacks() {
  case "$2" in
    *GLIBC_*) printf 'it needs glibc 2.35 or newer, as Ubuntu 22.04 and Debian 12 have'; return ;;
  esac
  lacks="$(LC_ALL=C ldd "$1" 2>/dev/null | awk '/=> not found/ && !seen[$1]++ { printf "%s%s", sep, $1; sep = ", " }')" || lacks=""
  if [ -z "$lacks" ]; then printf '%s' "$2"; return; fi
  if command -v apt-get >/dev/null 2>&1; then
    with="apt install libwayland-client0 libxkbcommon0 libxcb1 libxcb-randr0 libharfbuzz0b libfontconfig1 libfreetype6"
  elif command -v dnf >/dev/null 2>&1; then
    with="dnf install libwayland-client libxkbcommon libxcb harfbuzz fontconfig freetype"
  elif command -v pacman >/dev/null 2>&1; then
    with="pacman -S --needed wayland libxkbcommon libxcb harfbuzz fontconfig freetype2"
  elif command -v zypper >/dev/null 2>&1; then
    with="zypper install libwayland-client0 libxkbcommon0 libxcb1 libxcb-randr0 libharfbuzz0 libfontconfig1 libfreetype6"
  else
    printf 'these libraries are missing: %s' "$lacks"
    return
  fi
  printf 'these libraries are missing: %s. Run `sudo %s`, then install again' "$lacks" "$with"
}

# The archive's app under the work directory, checked before anything moves.
unpack_blood_app() {
  tar -tzf "${work}/${asset_name}" > "${work}/app-members" || die "could not read ${asset_name}"
  while IFS= read -r member; do
    case "$member" in
      "$asset_stem" | "$asset_stem/" | "$asset_stem/${blood_app}" | "$asset_stem/${blood_app}/"*) ;;
      *) die "unexpected archive member: $member" ;;
    esac
    case "/$member/" in */../* | */./*) die "unexpected archive member: $member" ;; esac
  done < "${work}/app-members"
  tar -tvzf "${work}/${asset_name}" | LC_ALL=C awk 'substr($0,1,1) !~ /[-d]/ { bad = 1 } END { exit bad }' \
    || die "${asset_name} contains a link"
  mkdir "${work}/blood-app"
  tar -xzf "${work}/${asset_name}" -C "${work}/blood-app" --no-same-owner
  app="${work}/blood-app/${asset_stem}/${blood_app}"
  [ -x "${app}/${blood_program}" ] || die "${asset_name} has no Phux Blood program"
  [ "$(cat "${app}/${blood_build}" 2>/dev/null)" = "$app_build" ] \
    || die "${asset_name} holds another build; nothing was installed"
  if [ "$target" = aarch64-apple-darwin ]; then
    codesign --verify --deep --strict "$app" || die "the Phux Blood signature does not verify"
    # The rule of `phux update`, with our team at Apple (crates/phux/src/commands/update/desktop.rs). There is no way around it: a
    # test of a build without a certificate takes this line out of a copy.
    codesign --verify --deep --strict '-R=identifier "sh.phux.blood" and anchor apple generic and certificate leaf[subject.OU] = "AE44G4MFLU"' --check-notarization "$app" 2>/dev/null || die "Apple has not notarized this Phux Blood as ours; nothing was installed"
    [ "$(plist "$app" CFBundleIdentifier)" = sh.phux.blood ] || die "${asset_name} is not Phux Blood"
    minimum_macos="$(plist "$app" LSMinimumSystemVersion)" || die "the bundle has no minimum macOS version"
    this_macos="$(sw_vers -productVersion)"
    macos_at_least "$this_macos" "$minimum_macos" \
      || die "Phux Blood needs macOS ${minimum_macos} or newer; this Mac has ${this_macos}. Nothing was installed."
  else
    said="$("${app}/${blood_program}" --version 2>&1)" \
      || die "Phux Blood does not run here: $(blood_lacks "${app}/${blood_program}" "$said"). Nothing was installed."
  fi
}

publish_blood_app() {
  if [ "$target" = aarch64-apple-darwin ]; then lock_applications; else lock_applications_linux; fi
  installed="${applications_dir}/${blood_app}"
  [ ! -L "$installed" ] || die "refusing to replace a symlink: ${installed}"
  if [ -e "$installed" ] && [ ! -f "${installed}/${blood_build}" ]; then
    die "refusing to replace an unrelated ${installed}"
  fi
  app_publish="$(mktemp -d "${applications_dir}/.phux-desktop-install.XXXXXX")"
  cp -Rp "$app" "${app_publish}/${blood_app}"
  app_publishing=1
  if [ -e "$installed" ]; then mv "$installed" "${app_publish}/previous.app"; fi
  app_published=1
  mv "${app_publish}/${blood_app}" "$installed"
  app_publishing=0
  # Where `phux update` looks for it.
  if [ -d "$install_dir" ] && [ -w "$install_dir" ]; then
    (cd "$applications_dir" && pwd -P) > "${install_dir}/.phux-blood-app"
  fi
}

# The app that opens phux:// links, by its menu entry. Empty without one.
links_app() { xdg-mime query default x-scheme-handler/phux 2>/dev/null || true; }

# A desktop that nobody told which app opens the links takes the first by name, which the new entry would be.
keep_links() {
  if [ -n "$1" ] && [ "$(links_app)" != "$1" ]; then xdg-mime default "$1" x-scheme-handler/phux >/dev/null 2>&1 || true; fi
}

# The channel's CLI, unless a package manager keeps the one here.
install_blood_cli() {
  if [ ! -e "${install_dir}/phux" ] && has_cli; then
    phux_message warn "another phux CLI is here already and stays; Phux Blood may ask for a newer server"
    return
  fi
  repo=0
  install_cli "" ""
}

# [APPLE]: a second line for the person, when verify_signature had nothing to check our signature with.
only_checksums() {
  command -v minisign >/dev/null 2>&1 \
    || printf '\nminisign is not installed, so the downloads were checked by their SHA-256 and not by the signature of our release key.%s' "${1:-}"
}

install_blood_app() {
  case "$target" in
    aarch64-apple-darwin)
      [ "$dry_run" -eq 1 ] || [ "$(uname -s)" = Darwin ] || die "the macOS build of Phux Blood installs only on macOS"
      blood_app="Phux Blood.app" blood_program=Contents/MacOS/phux-blood blood_build=Contents/Resources/phux-build ;;
    *) blood_app=phux-blood blood_program=phux-blood blood_build=phux-build ;;
  esac
  load_manifest "$channel" "${work}/manifest"
  if tracks_commits; then named=sha form='[0-9a-f]{40}'; else named=version form="$SEMVER"; fi
  build_id="$(manifest_value "${work}/manifest" "products.phux-blood.${named}")"
  [ -n "$build_id" ] || die "the ${channel} channel has no Phux Blood yet; nothing was installed"
  matches "$build_id" "$form" || die "the manifest names an invalid Phux Blood ${named}"
  if tracks_commits; then app_build="${channel}.${build_id}"; else app_build="v${build_id}"; fi
  # Its signed checksum counts; the manifest has none for it.
  build_sha256=""
  name_asset phux-desktop "$target"
  if [ "$dry_run" -eq 1 ]; then
    print_plan phux-desktop "${applications_dir}/${blood_app}"
    return
  fi
  fetch_verified "the ${channel} channel has no Phux Blood for ${target} yet"
  unpack_blood_app
  app_id="$build_id"
  install_blood_cli
  publish_blood_app
  detail ok "installed Phux Blood ${app_id} to ${installed}"
  where="$(pretty_path "$(cd "$applications_dir" && pwd -P)")"
  if [ "$target" = aarch64-apple-darwin ]; then
    register_bundle_macos "$installed"
    app_installed="Phux Blood is installed. Open Phux Blood from ${where}.$(only_checksums " Apple's signature and our team there were checked on the app.")"
    return
  fi
  bundle="$(cd "$installed" && pwd -P)"
  opened="$(links_app)"
  register_desktop_entry "${installed}/sh.phux.blood.desktop" sh.phux.blood phux-blood sh.phux.blood.png \
    || phux_message warn "could not register the menu entry; run ${bundle}/phux-blood"
  keep_links "$opened"
  app_installed="Phux Blood is installed. Open Phux Blood from your apps (or run \`$(shell_quote "${bundle}/phux-blood")\`).$(only_checksums)"
}

