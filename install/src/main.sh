
# --- main --------------------------------------------------------------------

channel="${PHUX_CHANNEL:-stable}"
pin=""
pinned_flag=""
pin_sha256=""
install_dir="${PHUX_INSTALL_DIR:-${HOME:-}/.local/bin}"
applications_dir="${PHUX_DESKTOP_APPLICATIONS_DIR:-}"
app_wanted=0
dry_run=0
verbose=0
os=""
arch=""
modify_path=1
case "${PHUX_NO_MODIFY_PATH:-}" in '' | 0) ;; *) modify_path=0 ;; esac
service=ask
case "${PHUX_NO_SERVICE:-}" in '' | 0) ;; *) service=0 ;; esac
# A chosen place or platform means the archive; so does PHUX_NO_REPO.
repo=1
case "${PHUX_NO_REPO:-}" in '' | 0) ;; *) repo=0 ;; esac
[ -z "${PHUX_INSTALL_DIR:-}" ] || repo=0

while [ "$#" -gt 0 ]; do
  case "$1" in
    --channel | --version | --revision | --sha256 | --install-dir | --applications-dir | --os | --arch)
      [ "$#" -ge 2 ] && [ -n "$2" ] || die "$1 requires a value"
      ;;
  esac
  case "$1" in
    --channel) channel="$2" ;;
    --version)
      pin="${2#v}"
      pinned_flag=--version
      ;;
    --revision) pin="$2" pinned_flag=--revision ;;
    --sha256) pin_sha256="$2" ;;
    --install-dir) install_dir="$2" repo=0 ;;
    --applications-dir) applications_dir="$2" ;;
    --os) os="$2" repo=0 ;;
    --arch) arch="$2" repo=0 ;;
    # --rune is the app's earlier flag; scripts and bookmarks still pass it.
    --app | --desktop | --rune) app_wanted=1 ;;
    --dry-run) dry_run=1 ;;
    --verbose) verbose=1 ;;
    --no-modify-path) modify_path=0 ;;
    --no-repo) repo=0 ;;
    --service) service=1 ;;
    --no-service) service=0 ;;
    --help | -h) usage; exit 0 ;;
    *) die "unknown option: $1" ;;
  esac
  case "$1" in --app | --desktop | --rune | --dry-run | --verbose | --no-modify-path | --no-repo | --service | --no-service) shift ;; *) shift 2 ;; esac
done

[ "$app_wanted" -eq 0 ] || [ -z "$pin" ] || die "pins do not combine with --app"
# next was called blood while phux 2.0 was made. A build of that name can still be pinned.
if [ "$channel" = blood ] && [ -z "$pin" ]; then
  printf 'the blood channel is called next now; this installs from next\n' >&2
  channel=next
fi
case "$channel" in
  latest) channel=stable ;;
  stable | next | blood | lts) ;;
  *) die "--channel must be stable, latest, next, or lts" ;;
esac
if [ -n "$pin" ]; then
  if tracks_commits; then
    [ "$pinned_flag" = --revision ] && matches "$pin" '[0-9a-f]{40}' \
      || die "on the $channel channel, pin a build with --revision <40-character commit>"
  else
    [ "$pinned_flag" = --version ] && matches "$pin" "$SEMVER" \
      || die "on the $channel channel, pin a release with --version X.Y.Z"
  fi
fi
[ -z "$pin_sha256" ] || { [ -n "$pin" ] && matches "$pin_sha256" '[0-9a-f]{64}'; } \
  || die "--sha256 needs 64 lowercase hex digits and a --version or --revision pin"
[ -n "$install_dir" ] || die "--install-dir resolved to an empty path"
if [ -z "$applications_dir" ]; then
  case "${os:-$(uname -s)}" in
    [Ll]inux) applications_dir="$(linux_data_home)" ;;
    *) if [ -w /Applications ]; then applications_dir=/Applications; else applications_dir="${HOME:-}/Applications"; fi ;;
  esac
fi

case "${os:-$(uname -s)}/${arch:-$(uname -m)}" in
  [Dd]arwin/arm64 | [Dd]arwin/aarch64) target=aarch64-apple-darwin ;;
  [Ll]inux/x86_64 | [Ll]inux/amd64) target=x86_64-unknown-linux-gnu ;;
  [Ll]inux/arm64 | [Ll]inux/aarch64) target=aarch64-unknown-linux-gnu ;;
  [Dd]arwin/x86_64) die "there is no phux for an Intel Mac" ;;
  *) die "no phux release for ${os:-$(uname -s)}/${arch:-$(uname -m)}" ;;
esac

work="$(mktemp -d)"
cli_locked=0
cli_publishing=0
cli_published=""
cli_publish=""
app_publishing=0
app_published=0
app_publish=""
app_locked=0
app_lock=""
cleanup() {
  rollback_cli
  rollback_app || true
  rm -rf "$work" "$cli_publish" "$app_publish"
  [ "$cli_locked" -eq 0 ] || rmdir "${install_dir}/.phux-install.lock" 2>/dev/null || true
  [ "$app_locked" -eq 0 ] || rmdir "$app_lock" 2>/dev/null || true
}
trap cleanup EXIT
trap_signals

cli_archive=0
app_installed=""
if [ "$app_wanted" -eq 1 ]; then
  install_blood_app
else
  install_cli "$pin" "$pin_sha256"
fi
[ "$dry_run" -eq 1 ] || offer_service
[ "$dry_run" -eq 1 ] || hand_over_server
if [ "$dry_run" -eq 1 ]; then
  :
elif [ -n "$app_installed" ]; then
  [ "$cli_archive" -eq 0 ] || report_path
  printf '%s\n' "$app_installed"
else
  report_path
fi
