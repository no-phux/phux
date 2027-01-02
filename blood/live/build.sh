#!/usr/bin/env sh
# Assembles a standalone workspace in `blood/.work/live` (separate from `blood/.work/desk`,
# modifying no existing repo files) to test, lint, and build `blood/live` for wasm32.
set -eu

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
BLOOD="${BLOOD:-/home/phall/blood-toolchains/blood-02d7dd3e91/blood}"
WORK="${ROOT}/blood/.work/live"
DESK_PKG="${ROOT}/blood/.work/desk/pkg"

mkdir -p "${WORK}"
rsync -a --delete --exclude=.blood --exclude=package.lock --exclude=/client/package.blood "${ROOT}/blood/client" "${ROOT}/blood/words" "${ROOT}/blood/live" "${WORK}/"

if [ -d "${DESK_PKG}" ]; then
    mkdir -p "${WORK}/pkg"
    rsync -a --delete --exclude=.blood "${DESK_PKG}/" "${WORK}/pkg/"
    # Rewrite client/package.blood inside the scratch workspace to use workspace pkg/* (same as desk.ts).
    sed -E 's/(name: "[A-Za-z0-9_.]+"), source: \.(Blood|Git \{[^}]*\})(, caps: \[[^]]*\])?/\1/g' \
        "${ROOT}/blood/client/package.blood" > "${WORK}/client/package.blood.tmp"
    if [ ! -f "${WORK}/client/package.blood" ] || ! cmp -s "${WORK}/client/package.blood.tmp" "${WORK}/client/package.blood"; then
        mv -f "${WORK}/client/package.blood.tmp" "${WORK}/client/package.blood"
    else
        rm -f "${WORK}/client/package.blood.tmp"
    fi
    WS_CONTENT='Workspace {
    members: ["client", "words", "live", "pkg/**"]
}
'
else
    cp -f "${ROOT}/blood/client/package.blood" "${WORK}/client/package.blood"
    if [ -f "${ROOT}/blood/package.lock" ]; then
        cp -f "${ROOT}/blood/package.lock" "${WORK}/package.lock"
    fi
    WS_CONTENT='Workspace {
    members: ["client", "words", "live"]
}
'
fi

printf '%s' "${WS_CONTENT}" > "${WORK}/workspace.blood.tmp"
if [ ! -f "${WORK}/workspace.blood" ] || ! cmp -s "${WORK}/workspace.blood.tmp" "${WORK}/workspace.blood"; then
    mv -f "${WORK}/workspace.blood.tmp" "${WORK}/workspace.blood"
else
    rm -f "${WORK}/workspace.blood.tmp"
fi

printf '{"lexicon": true}\n' > "${WORK}/blood-lint.json.tmp"
if [ ! -f "${WORK}/blood-lint.json" ] || ! cmp -s "${WORK}/blood-lint.json.tmp" "${WORK}/blood-lint.json"; then
    mv -f "${WORK}/blood-lint.json.tmp" "${WORK}/blood-lint.json"
else
    rm -f "${WORK}/blood-lint.json.tmp"
fi

if [ ! -d "${DESK_PKG}" ]; then
    (cd "${WORK}" && "${BLOOD}" pkg fetch)
fi

CMD="${1:-all}"
shift || true

LINT_FILES="live.blood server.blood server_wire.blood server_views.blood server_apply.blood server_apply_ops.blood panes.blood panes_shell.blood panes_agent.blood live_tests.blood"

case "${CMD}" in
    test)
        cd "${WORK}/live"
        exec "${BLOOD}" test . "$@"
        ;;
    lint)
        cd "${WORK}/live"
        # shellcheck disable=SC2086
        exec "${BLOOD}" lint ${LINT_FILES} "$@"
        ;;
    wasm)
        OUT="${1:-/tmp/phux-live.wasm}"
        cd "${WORK}/live"
        exec "${BLOOD}" build live --target wasm32-unknown-unknown --emit cdylib --release --opt z -o "${OUT}"
        ;;
    all)
        cd "${WORK}/live"
        "${BLOOD}" test .
        # shellcheck disable=SC2086
        "${BLOOD}" lint ${LINT_FILES}
        "${BLOOD}" build live --target wasm32-unknown-unknown --emit cdylib --release --opt z -o /tmp/phux-live.wasm
        ;;
    *)
        echo "usage: $0 [test|lint|wasm [OUT]|all]" >&2
        exit 2
        ;;
esac
