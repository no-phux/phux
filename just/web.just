# Browser client: clients/phux-web and its VT engine driver. CI runs the two
# halves in parallel. Only the client enters `nix develop .#browser`, which
# adds a Chrome matched to chromedriver. `web-check` runs both, in this order.


# The whole `web` lane, locally and for `just web-check`.
[group('web')]
[doc('Browser lane: engine ABI, wasm-pack tests, shipping package, headless Chrome.')]
web-check: web-vt-check web-client-check

# The blood workflow builds the committed engine and runs this on it.
[group('web')]
[doc('VT half of the browser lane: engine ABI and wasm-pack tests.')]
web-vt-check:
    #!/usr/bin/env bash
    set -euo pipefail
    node --test clients/phux-web/scripts/test-vt-wasm.mjs
    (cd clients/phux-web && wasm-pack test --node --locked --test vt_smoke --test vt_snapshot)

[group('web')]
[doc('Client half of the browser lane: wasm-pack tests, shipping package, headless Chrome.')]
web-client-check:
    #!/usr/bin/env bash
    set -euo pipefail
    (cd clients/phux-web && wasm-pack test --node --locked)
    (cd clients/phux-web && wasm-pack build --target web --release --out-dir pkg --locked)
    bun tools/main.ts web-browser
