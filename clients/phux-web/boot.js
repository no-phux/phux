// Starts the standalone page (index.html) from the wasm-pack package in ./pkg.
// A file of its own, so the page's CSP needs no inline script.
import init, { start_page } from "./pkg/phux_web.js";

await init();
await start_page();
