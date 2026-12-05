# Exact OTA documents

From `clients/rune`, render the packager's documents without packaging or signing:

```sh
cargo xtask ios ota-documents \
  --base-url https://private.example/rune-preview/ --version BUNDLE_BUILD_VERSION
```

This pure command prints one schema-1 JSON object and a trailing newline:
`{"schema":1,"manifest_xml":"…","html":"…"}`. Decode the JSON strings as UTF-8
to recover the exact `manifest.plist` and `index.html` bytes produced by the
shared packager renderer. `--version` is `CFBundleVersion`, not the marketing
version.

No app, profile, keychain, Apple tool, device, network or filesystem mutation is
involved. Invalid URLs fail with status 1 and no stdout; argument errors use
status 2. The HTTPS URL must have a valid host (IPv6 literals require brackets),
an optional numeric port, and no credentials, query or fragment. Accepted URL
spelling is retained, with one trailing directory slash.
