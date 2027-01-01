# A bad Rune release

What to do when a published desktop app build is broken. Rune is the app's
code name and release train (`rune-v*` tags). How Rune releases are cut is in
[Releasing](../releasing.md#phux-rune).

Clients refuse older versions, so nothing published can pull a bad build back
off a machine that took it. **The way out is forward.** Qualification before
upload and the updater's off-screen GPU launch check stand in front of that,
but neither opens a real window on the user's machine, so a crash there can
still ship.

1. **Stop it spreading.** Put the last good feed back first, so clients that
   have not taken the bad version stop being offered it. Run from a checkout
   of `main` with the release tags fetched (`git fetch --tags`):

   ```sh
   good=0.1.N
   dir="$(mktemp -d)"
   gh release download "rune-v$good" --repo no-phux/phux --dir "$dir" \
     --pattern '*.zip' --pattern '*.tar.gz' --pattern '*.sha256'
   git show "rune-v$good:crates/phux-protocol/src/lib.rs" > "$dir/lib.rs"
   sha="$(git rev-parse "rune-v$good^{commit}")"
   (cd clients/rune && cargo xtask feed build "$good" "$sha" "$dir" "$dir/lib.rs") > "$dir/rune.json"
   GH_REPO=no-phux/phux bun tools/main.ts replace-assets channels "$dir/rune.json"
   ```

2. **Say so.** Edit the bad release's notes to name the problem. Keep the tag
   and release: versions are never reused, and the next tag must sort above it.
3. **Fix forward.** Ship the fix as a higher version through the normal steps.
   The feed moves to it by itself, and clients on the bad build update as
   usual, if they still start.
4. **A build that won't start can't update itself.** Those users reinstall:
   `curl -fsSL https://phux.sh/install | sh -s -- --app` takes whatever the
   feed names, even an older version, and keeps their settings and sessions.
