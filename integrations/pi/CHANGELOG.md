# Changelog

## Unreleased

### Features

- **Renamed tools and arguments.** Use the phux MCP server's names: `phux_ls`
  (was `phux_list`), `phux_agent_list` (was `phux_panes`), `phux_new` (was
  `phux_create`), `phux_watch` (was `phux_watch_events`), `timeout_secs` (was
  `timeout_seconds`) and `retain_secs` (was `retain_seconds`); `phux_watch` takes
  `timeout_secs` in place of `duration_ms`. Old argument names are still accepted,
  but no longer advertised. Old tool names are gone: update any `--tools` list or
  `defaultTools` setting that names them.
- Add native paste, acknowledged agent prompt, agent/resource wait, server status,
  and runtime-info tools while preserving branch-local aliases and lifecycle metadata.
- Expose snapshot tail/unwrap, wait regex/output-only/tail, and retained spawn output.

### Safety

- Default run and wait operations to 30 seconds, with coherent finite local
  subprocess deadlines and cancellation propagation.
- Refuse input and destructive writes to Pi's hosting pane after alias/group
  resolution, and reject broad raw write selectors rather than falling back to focus.
- Preserve command exits, wait timeouts, delivery receipts/uncertainty, and
  output-only diagnostics without retrying mutations.

## [0.14.0](https://github.com/no-phux/phux/compare/pi-extension-v0.13.2...pi-extension-v0.14.0) (2027-01-01)


### ⚠ BREAKING CHANGES

* **plugins:** mail through `phux chat run` is gone.

### Features

* **plugins:** move agents, creators and plugins to 2.0 ([ec68809](https://github.com/no-phux/phux/commit/ec6880997ff04fad1350f3e723c9e9576e61efa8))

## [0.13.2](https://github.com/no-phux/phux/compare/pi-extension-v0.13.1...pi-extension-v0.13.2) (2026-12-26)


### Bug Fixes

* **integrations:** report agents to a 2.0 server ([#3990](https://github.com/no-phux/phux/issues/3990)) ([58f5152](https://github.com/no-phux/phux/commit/58f51522d66b384c24e75dbc7c0589da191f80a9))

## [0.13.1](https://github.com/no-phux/phux/compare/pi-extension-v0.13.0...pi-extension-v0.13.1) (2026-12-23)


### Bug Fixes

* **integrations:** stop at a phux of another protocol and say what to update ([6d168b9](https://github.com/no-phux/phux/commit/6d168b987ad5d40145a5dc85d5c6f71dac902e74))

## [0.13.0](https://github.com/no-phux/phux/compare/pi-extension-v0.12.2...pi-extension-v0.13.0) (2026-12-22)


### Features

* **pi:** use the MCP tool and argument names ([#3779](https://github.com/no-phux/phux/issues/3779)) ([0335e62](https://github.com/no-phux/phux/commit/0335e62a0d3f039ba106b07f3f0990f8eba491e3))


### Bug Fixes

* **integrations:** report for a pane only when phux confirms it ([c1ec0af](https://github.com/no-phux/phux/commit/c1ec0af82154435ea4704a8e4d6b8a183aad133c))
* **lease:** a --ttl take outlives the command ([#3841](https://github.com/no-phux/phux/issues/3841)) ([2e37f35](https://github.com/no-phux/phux/commit/2e37f3571673505215e8dc9f5135c252e238928e))

## [0.12.2](https://github.com/no-phux/phux/compare/pi-extension-v0.12.1...pi-extension-v0.12.2) (2026-12-21)


### Documentation

* shorten the README and replace stale inventories with live references ([726b85b](https://github.com/no-phux/phux/commit/726b85b9678b23f27a9061d42667f25986664308))

## [0.12.1](https://github.com/no-phux/phux/compare/pi-extension-v0.12.0...pi-extension-v0.12.1) (2026-12-19)


### Bug Fixes

* **pi:** reconcile a failed session open against the verified host once ([bffa3d3](https://github.com/no-phux/phux/commit/bffa3d3515cd6faf4ae4408303194e61ea65c2fd))

## [0.12.0](https://github.com/no-phux/phux/compare/pi-extension-v0.11.4...pi-extension-v0.12.0) (2026-12-13)


### Features

* **mail:** recover interrupted deliveries and integrate Codex and Rex ([09ba562](https://github.com/no-phux/phux/commit/09ba5620600e6cda430e886a79a0284c64941c80))

## [0.11.4](https://github.com/no-phux/phux/compare/pi-extension-v0.11.3...pi-extension-v0.11.4) (2026-12-03)


### Bug Fixes

* **share:** keep excluded files out of mv targets, the feed and the scan ([#3187](https://github.com/no-phux/phux/issues/3187)) ([447f3cb](https://github.com/no-phux/phux/commit/447f3cbfba9bb53625e0b10b84b6772812f3f8ea))


### Refactors

* **pi:** register every tool through one helper ([2304101](https://github.com/no-phux/phux/commit/2304101e6765cb4f0496fa368dad343e166d07a1))

## [0.11.3](https://github.com/no-phux/phux/compare/pi-extension-v0.11.2...pi-extension-v0.11.3) (2026-12-01)


### Refactors

* **pi:** share native tool execution mechanics ([#3109](https://github.com/no-phux/phux/issues/3109)) ([614aa3b](https://github.com/no-phux/phux/commit/614aa3b1a2196b172820583f3e9309a8d442f448))

## [0.11.2](https://github.com/no-phux/phux/compare/pi-extension-v0.11.1...pi-extension-v0.11.2) (2026-11-29)


### Refactors

* **integrations:** share mail and ownership logic ([#3095](https://github.com/no-phux/phux/issues/3095)) ([2f90a69](https://github.com/no-phux/phux/commit/2f90a69eff888afc0fb2660a58dad3a03c36a619))

## [0.11.1](https://github.com/no-phux/phux/compare/pi-extension-v0.11.0...pi-extension-v0.11.1) (2026-11-26)


### Refactors

* dissolve scripts/ into dev, install, packaging and tools ([#2906](https://github.com/no-phux/phux/issues/2906)) ([e128078](https://github.com/no-phux/phux/commit/e1280780a92bb8aae9a543c664be22edb5768cbf))

## [0.11.0](https://github.com/no-phux/phux/compare/pi-extension-v0.10.1...pi-extension-v0.11.0) (2026-11-24)


### Features

* **chat:** add native scoped buddy and agent conversations ([#2915](https://github.com/no-phux/phux/issues/2915)) ([7ab5109](https://github.com/no-phux/phux/commit/7ab5109b8b1f61a23ef303ca4eede66e47ac8a04))

## [0.10.1](https://github.com/no-phux/phux/compare/pi-extension-v0.10.0...pi-extension-v0.10.1) (2026-11-23)


### Performance

* **build:** trim standalone MCP and Cargo routing work ([#2860](https://github.com/no-phux/phux/issues/2860)) ([ed19b83](https://github.com/no-phux/phux/commit/ed19b8365b32ee82057d366ce706c7dff9e40ff0))

## [0.10.0](https://github.com/no-phux/phux/compare/pi-extension-v0.9.2...pi-extension-v0.10.0) (2026-11-14)


### Features

* **agent:** unique %name per agent pane, and opencode 1.x support ([#2485](https://github.com/no-phux/phux/issues/2485)) ([93a0b48](https://github.com/no-phux/phux/commit/93a0b4857619fd5023625e771df2bed675cc26ac))

## [0.9.2](https://github.com/no-phux/phux/compare/pi-extension-v0.9.1...pi-extension-v0.9.2) (2026-11-11)


### Documentation

* **pi:** note the npm 12 pack report; publish the pack fix as 0.9.2 ([#2237](https://github.com/no-phux/phux/issues/2237)) ([64ca10c](https://github.com/no-phux/phux/commit/64ca10c66e5ec48a44860f436cad77c652ef1829))

## [0.9.1](https://github.com/no-phux/phux/compare/pi-extension-v0.9.0...pi-extension-v0.9.1) (2026-11-11)


### Bug Fixes

* **integrations:** refuse non-terminal targets in the terminal tools ([#2176](https://github.com/no-phux/phux/issues/2176)) ([6b6a633](https://github.com/no-phux/phux/commit/6b6a6332be997d778e9ff43c2b427230e256ebad))
* **pi:** read npm 12's pack report so the release can package ([#2206](https://github.com/no-phux/phux/issues/2206)) ([57db471](https://github.com/no-phux/phux/commit/57db471be68c31324ea9fb932f83071c317e0aab))

## [0.9.0](https://github.com/no-phux/phux/compare/pi-extension-v0.8.1...pi-extension-v0.9.0) (2026-11-10)


### Features

* **integrations:** list and read every resource kind ([#2160](https://github.com/no-phux/phux/issues/2160)) ([4edc3bd](https://github.com/no-phux/phux/commit/4edc3bdfa4de57c0dffcc49fa99950a1a4c724f7))

## [0.8.1](https://github.com/no-phux/phux/compare/pi-extension-v0.8.0...pi-extension-v0.8.1) (2026-10-27)


### Documentation

* use one canonical one-liner and fix protocol and windows claims ([#1797](https://github.com/no-phux/phux/issues/1797)) ([1855dda](https://github.com/no-phux/phux/commit/1855dda8c0dc4a5dd293f7cde525f2f2a60bf97b))

## [0.8.0](https://github.com/no-phux/phux/compare/pi-extension-v0.7.1...pi-extension-v0.8.0) (2026-10-22)


### Features

* **agents:** mail reaches the agent's conversation, never its terminal ([#1721](https://github.com/no-phux/phux/issues/1721)) ([b25f28e](https://github.com/no-phux/phux/commit/b25f28e02324636311892f2a16efffd4230ddd0f))

## [0.7.1](https://github.com/no-phux/phux/compare/pi-extension-v0.7.0...pi-extension-v0.7.1) (2026-10-19)


### Documentation

* conserve live contracts and make historical decisions searchable ([#1643](https://github.com/no-phux/phux/issues/1643)) ([bb4e5da](https://github.com/no-phux/phux/commit/bb4e5daf69896fded96136a954377513b387e5da))

## [0.7.0](https://github.com/no-phux/phux/compare/pi-extension-v0.6.0...pi-extension-v0.7.0) (2026-10-16)


### Features

* **agent:** support ACP-owned sessions across harnesses ([#1431](https://github.com/no-phux/phux/issues/1431)) ([2696d16](https://github.com/no-phux/phux/commit/2696d16a273f58da0d100dda61816f6a8d50f314))

## [0.6.0](https://github.com/no-phux/phux/compare/pi-extension-v0.5.1...pi-extension-v0.6.0) (2026-10-15)


### Features

* **native:** read terminal omp conversations in gpui ([#1375](https://github.com/no-phux/phux/issues/1375)) ([2d267e7](https://github.com/no-phux/phux/commit/2d267e7a9ac331e91dab44afde9d7dddee64e0d7))

## [0.5.1](https://github.com/no-phux/phux/compare/pi-extension-v0.5.0...pi-extension-v0.5.1) (2026-10-15)


### Bug Fixes

* **pi:** defer runtime imports until package activation ([a4f45b6](https://github.com/no-phux/phux/commit/a4f45b63e3c80959b033ae57b04a9aec3367486f))

## [0.5.0](https://github.com/no-phux/phux/compare/pi-extension-v0.4.1...pi-extension-v0.5.0) (2026-10-09)


### Features

* **agent:** native agent transcripts over provider_raw (phux.transcript/v1, ADR-0156) ([#1106](https://github.com/no-phux/phux/issues/1106)) ([5b1c728](https://github.com/no-phux/phux/commit/5b1c728357aae676d222a96c94acfb6294d101eb))


### Bug Fixes

* **integrations:** align plugins with current harness APIs ([ddee98e](https://github.com/no-phux/phux/commit/ddee98e339e9b76fe6a2a5c62450813ff0cb4cfb))

## [0.4.1](https://github.com/no-phux/phux/compare/pi-extension-v0.4.0...pi-extension-v0.4.1) (2026-10-05)


### Bug Fixes

* **integrations:** fence session adoption and support RPC selection ([6b3c3c1](https://github.com/no-phux/phux/commit/6b3c3c127ee8e6e40cb819a6bbe8093b7d4843fd))
* **integrations:** restore Pi fleet context and hosting identity ([9f8270e](https://github.com/no-phux/phux/commit/9f8270e0b6bfc3ade63cb3e229f32952b7fa5066))

## [0.4.0](https://github.com/no-phux/phux/compare/pi-extension-v0.3.0...pi-extension-v0.4.0) (2026-10-01)


### Features

* **integrations:** complete native terminal controls for OMP OpenCode and Pi ([7ee9fa3](https://github.com/no-phux/phux/commit/7ee9fa37f8acb3f672f10fac8dcb08d92b9341b5))


### Refactors

* repo-wide cull of dead code, redundant tests, and hack patches ([#888](https://github.com/no-phux/phux/issues/888)) ([1f73694](https://github.com/no-phux/phux/commit/1f73694e73686cac06b9f27455cb061f0328f842))

## [0.3.0](https://github.com/no-phux/phux/compare/pi-extension-v0.2.3...pi-extension-v0.3.0) (2026-09-13)


### Features

* **integrations:** emit AgentSession lifecycle from pi and opencode ([467883e](https://github.com/no-phux/phux/commit/467883ed32f8c0dfd992b5c804cd88bf99ac1985))


### Refactors

* **integrations:** move shared runtime to neutral ownership ([a5abca9](https://github.com/no-phux/phux/commit/a5abca918322924d5104651b603dc789c9433364))

## [0.2.3](https://github.com/no-phux/phux/compare/pi-extension-v0.2.2...pi-extension-v0.2.3) (2026-09-07)


### Bug Fixes

* **ci:** retry the npm audit gates on registry outage instead of failing ([87e2257](https://github.com/no-phux/phux/commit/87e22571c5e1a9b6196691bda8198189d07d49d7))

## [0.2.2](https://github.com/no-phux/phux/compare/pi-extension-v0.2.1...pi-extension-v0.2.2) (2026-09-02)


### Bug Fixes

* **integrations:** publish npm packages through OIDC ([#496](https://github.com/no-phux/phux/issues/496)) ([6c02514](https://github.com/no-phux/phux/commit/6c025145))

## [0.2.1](https://github.com/phall1/phux/compare/pi-extension-v0.2.0...pi-extension-v0.2.1) (2026-08-27)


### Bug Fixes

* **integrations:** size the pi process-group startup budget to real cold starts ([c1d25a1](https://github.com/phall1/phux/commit/c1d25a1da75aa9df3570f24a9ff77e6a23845cff))

## [0.2.0](https://github.com/phall1/phux/compare/pi-extension-v0.1.0...pi-extension-v0.2.0) (2026-08-14)


### ⚠ BREAKING CHANGES

* **cli:** the following deprecated spellings no longer parse. Each now fails with clap's ordinary unknown-subcommand/unknown-flag error (exit 2), not a panic:

### Features

* **agents:** append cache-preserving fleet context ([#336](https://github.com/phall1/phux/issues/336)) ([3e7807c](https://github.com/phall1/phux/commit/3e7807c3f8e45e16fe9506616e8caeaaf185548c))
* **cli:** release-candidate pass: remove deprecated spellings and add phux update ([#379](https://github.com/phall1/phux/issues/379)) ([d8fe06c](https://github.com/phall1/phux/commit/d8fe06c6fe9312f0cbf094155f3e93dac0446382))
* **integrations:** ship first-class agent plugins ([1510b59](https://github.com/phall1/phux/commit/1510b591f454377d3cf5cf67d8309aa33b76502c))
* land agent integration foundation ([#243](https://github.com/phall1/phux/issues/243)) ([44ade38](https://github.com/phall1/phux/commit/44ade3883359c0e0dd90c40ecaccdd5622b4b1ac))
* **pi:** add shared phux terminal integration ([#223](https://github.com/phall1/phux/issues/223)) ([66dc4d0](https://github.com/phall1/phux/commit/66dc4d09a1eb9d63eace45e863b8fa8360ad7f00))


### Bug Fixes

* **integrations:** declare identity only in the pi and opencode lifecycle reporters ([#383](https://github.com/phall1/phux/issues/383)) ([00d0149](https://github.com/phall1/phux/commit/00d01495ff21a9d13ab05cf91088d2e62ae8d837))
* **pi:** add spatial orchestration parity ([cb99f18](https://github.com/phall1/phux/commit/cb99f188bd8b0b4ba63c854342c00804a47420ec))
* **pi:** arbitrate global and project package copies ([#334](https://github.com/phall1/phux/issues/334)) ([d68e3a1](https://github.com/phall1/phux/commit/d68e3a1df9b6a2136d1cdb45d3dc32b19bd0cc1f))
