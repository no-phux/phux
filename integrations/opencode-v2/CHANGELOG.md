# Changelog

## [0.17.1](https://github.com/no-phux/phux/compare/opencode-plugin-v0.17.0...opencode-plugin-v0.17.1) (2027-01-01)


### Bug Fixes

* **opencode:** what OpenCode asks waits in the list though no chat is open ([77c4367](https://github.com/no-phux/phux/commit/77c436767ec997a25759342d724f05bc9a075e63)), closes [#4153](https://github.com/no-phux/phux/issues/4153)

## [0.17.0](https://github.com/no-phux/phux/compare/opencode-plugin-v0.16.5...opencode-plugin-v0.17.0) (2027-01-01)


### ⚠ BREAKING CHANGES

* **plugins:** mail through `phux chat run` is gone.

### Features

* **plugins:** move agents, creators and plugins to 2.0 ([ec68809](https://github.com/no-phux/phux/commit/ec6880997ff04fad1350f3e723c9e9576e61efa8))

## [0.17.0-blood.1](https://github.com/no-phux/phux/compare/opencode-plugin-v0.16.5...opencode-plugin-v0.17.0-blood.1) (2026-12-31)

For phux 2.0, under the npm tag `blood`. phux 1.x keeps 0.16.

### Features

* A chat can begin at OpenCode's first screen, before any message.
* phux learns which session a pane shows, and never what is said in it.
* `/phux` in OpenCode Desktop begins a session, and `/phux NAME` comes back to it.
* `phux_ls` takes the place of `phux_documents`.

### Bug Fixes

* The session stays when OpenCode loads the plugin again.

### Removed

* Mail through `phux chat run`, which phux 2.0 does not have.

## [0.16.5](https://github.com/no-phux/phux/compare/opencode-plugin-v0.16.4...opencode-plugin-v0.16.5) (2026-12-26)


### Bug Fixes

* **integrations:** report agents to a 2.0 server ([#3990](https://github.com/no-phux/phux/issues/3990)) ([58f5152](https://github.com/no-phux/phux/commit/58f51522d66b384c24e75dbc7c0589da191f80a9))

## [0.16.4](https://github.com/no-phux/phux/compare/opencode-plugin-v0.16.3...opencode-plugin-v0.16.4) (2026-12-25)


### Build System

* move to bun 1.5.0, just 1.60.0 and usage 7.7.0 ([#3945](https://github.com/no-phux/phux/issues/3945)) ([4f86f99](https://github.com/no-phux/phux/commit/4f86f99a5139b7a7d6d1c80e985bb868d9fd930f))

## [0.16.3](https://github.com/no-phux/phux/compare/opencode-plugin-v0.16.2...opencode-plugin-v0.16.3) (2026-12-23)


### Bug Fixes

* **integrations:** stop at a phux of another protocol and say what to update ([6d168b9](https://github.com/no-phux/phux/commit/6d168b987ad5d40145a5dc85d5c6f71dac902e74))

## [0.16.2](https://github.com/no-phux/phux/compare/opencode-plugin-v0.16.1...opencode-plugin-v0.16.2) (2026-12-22)


### Bug Fixes

* **integrations:** report for a pane only when phux confirms it ([c1ec0af](https://github.com/no-phux/phux/commit/c1ec0af82154435ea4704a8e4d6b8a183aad133c))

## [0.16.1](https://github.com/no-phux/phux/compare/opencode-plugin-v0.16.0...opencode-plugin-v0.16.1) (2026-12-21)


### Documentation

* shorten the README and replace stale inventories with live references ([726b85b](https://github.com/no-phux/phux/commit/726b85b9678b23f27a9061d42667f25986664308))

## [0.16.0](https://github.com/no-phux/phux/compare/opencode-plugin-v0.15.4...opencode-plugin-v0.16.0) (2026-12-20)


### Features

* **runtime:** use the MCP tool and argument names, with the old names as aliases ([#3735](https://github.com/no-phux/phux/issues/3735)) ([374aff2](https://github.com/no-phux/phux/commit/374aff27d0bf1db040bfa1e5d7b50bb1168ec36e))

## [0.15.4](https://github.com/no-phux/phux/compare/opencode-plugin-v0.15.3...opencode-plugin-v0.15.4) (2026-12-20)


### Documentation

* **opencode:** specify the exact package name for pinned plugin removal ([b78e2c8](https://github.com/no-phux/phux/commit/b78e2c8eece17bd79de97895befb3237162fc997))

## [0.15.3](https://github.com/no-phux/phux/compare/opencode-plugin-v0.15.2...opencode-plugin-v0.15.3) (2026-12-20)


### Bug Fixes

* **opencode:** register first tabs through the native terminal service ([715384e](https://github.com/no-phux/phux/commit/715384ed3969d15bd340e7df0455dac58a1b090c))
* **opencode:** reveal the exact native terminal tab after Desktop lists it ([9fef850](https://github.com/no-phux/phux/commit/9fef85015336fcd2e419bce3b09eac087417d60d))


### Documentation

* **opencode:** explain installation, reconnect, updates and removal ([3f4092b](https://github.com/no-phux/phux/commit/3f4092b1abe580422da20f83081ecec09293b40f))

## [0.15.2](https://github.com/no-phux/phux/compare/opencode-plugin-v0.15.1...opencode-plugin-v0.15.2) (2026-12-18)


### Bug Fixes

* **opencode:** reject out-of-range resource addresses before opening a tab ([70a99a3](https://github.com/no-phux/phux/commit/70a99a3aa10b513e1dede8efe9248b86f3a681c6))

## [0.15.1](https://github.com/no-phux/phux/compare/opencode-plugin-v0.15.0...opencode-plugin-v0.15.1) (2026-12-18)


### Bug Fixes

* **opencode:** open individual Phux resources in native terminal tabs ([ea2005f](https://github.com/no-phux/phux/commit/ea2005f7b383d830ce478b306b5c959a93ab37ab))

## [0.15.0](https://github.com/no-phux/phux/compare/opencode-plugin-v0.14.0...opencode-plugin-v0.15.0) (2026-12-18)


### Features

* **opencode:** open Phux in a native Desktop terminal panel ([7a3c458](https://github.com/no-phux/phux/commit/7a3c4584f98b4954bb2ae3d4e22e1e2bf801ee39))

## [0.14.0](https://github.com/no-phux/phux/compare/opencode-plugin-v0.13.0...opencode-plugin-v0.14.0) (2026-12-13)


### Features

* **mail:** recover interrupted deliveries and integrate Codex and Rex ([09ba562](https://github.com/no-phux/phux/commit/09ba5620600e6cda430e886a79a0284c64941c80))

## [0.13.0](https://github.com/no-phux/phux/compare/opencode-plugin-v0.12.2...opencode-plugin-v0.13.0) (2026-12-03)


### ⚠ BREAKING CHANGES

* **integrations:** remove the opencode desktop gui and stop committing built bundles

### Features

* **integrations:** remove the opencode desktop gui and stop committing built bundles ([8c564b6](https://github.com/no-phux/phux/commit/8c564b6c602b213daaf58e7b6bfa17d426fd8972))


### Bug Fixes

* **share:** keep excluded files out of mv targets, the feed and the scan ([#3187](https://github.com/no-phux/phux/issues/3187)) ([447f3cb](https://github.com/no-phux/phux/commit/447f3cbfba9bb53625e0b10b84b6772812f3f8ea))

## [0.12.2](https://github.com/no-phux/phux/compare/opencode-plugin-v0.12.1...opencode-plugin-v0.12.2) (2026-12-01)


### Refactors

* **pi:** share native tool execution mechanics ([#3109](https://github.com/no-phux/phux/issues/3109)) ([614aa3b](https://github.com/no-phux/phux/commit/614aa3b1a2196b172820583f3e9309a8d442f448))

## [0.12.1](https://github.com/no-phux/phux/compare/opencode-plugin-v0.12.0...opencode-plugin-v0.12.1) (2026-11-29)


### Refactors

* **integrations:** share mail and ownership logic ([#3095](https://github.com/no-phux/phux/issues/3095)) ([2f90a69](https://github.com/no-phux/phux/commit/2f90a69eff888afc0fb2660a58dad3a03c36a619))

## [0.12.0](https://github.com/no-phux/phux/compare/opencode-plugin-v0.11.2...opencode-plugin-v0.12.0) (2026-11-24)


### Features

* **chat:** add native scoped buddy and agent conversations ([#2915](https://github.com/no-phux/phux/issues/2915)) ([7ab5109](https://github.com/no-phux/phux/commit/7ab5109b8b1f61a23ef303ca4eede66e47ac8a04))

## [0.11.2](https://github.com/no-phux/phux/compare/opencode-plugin-v0.11.1...opencode-plugin-v0.11.2) (2026-11-24)


### Documentation

* cut the docs by 61%; make CI lanes exactly their recipes ([#2899](https://github.com/no-phux/phux/issues/2899)) ([1d5a118](https://github.com/no-phux/phux/commit/1d5a118073a10e2456b3f94ccee44d3d53718736))

## [0.11.1](https://github.com/no-phux/phux/compare/opencode-plugin-v0.11.0...opencode-plugin-v0.11.1) (2026-11-22)


### Bug Fixes

* **opencode:** keep opt-in fleet context out of the per-request prefix ([#2827](https://github.com/no-phux/phux/issues/2827)) ([162de4c](https://github.com/no-phux/phux/commit/162de4cc5382d3a13b169f72bea95bafeccc5142))

## [0.11.0](https://github.com/no-phux/phux/compare/opencode-plugin-v0.10.0...opencode-plugin-v0.11.0) (2026-11-19)


### Features

* make phux a composable public runtime ([#2662](https://github.com/no-phux/phux/issues/2662)) ([c7cac8b](https://github.com/no-phux/phux/commit/c7cac8bb7b297b74c420f54a0bdff1f131e3b76c))

## [0.10.0](https://github.com/no-phux/phux/compare/opencode-plugin-v0.9.3...opencode-plugin-v0.10.0) (2026-11-14)


### Features

* **agent:** unique %name per agent pane, and opencode 1.x support ([#2485](https://github.com/no-phux/phux/issues/2485)) ([93a0b48](https://github.com/no-phux/phux/commit/93a0b4857619fd5023625e771df2bed675cc26ac))

## [0.9.3](https://github.com/no-phux/phux/compare/opencode-plugin-v0.9.2...opencode-plugin-v0.9.3) (2026-11-13)


### Bug Fixes

* **rune:** honor option as meta on rune dev 2612be7 ([#2442](https://github.com/no-phux/phux/issues/2442)) ([3ed78fb](https://github.com/no-phux/phux/commit/3ed78fbe3c36cfe156758b63d111cca6bc33f9e8))

## [0.9.2](https://github.com/no-phux/phux/compare/opencode-plugin-v0.9.1...opencode-plugin-v0.9.2) (2026-11-13)


### Bug Fixes

* **agent:** unstick opencode setup on a fresh install ([#2414](https://github.com/no-phux/phux/issues/2414)) ([20eafcc](https://github.com/no-phux/phux/commit/20eafcc14ac6be57450c8a7fffb813369711b5db))

## [0.9.1](https://github.com/no-phux/phux/compare/opencode-plugin-v0.9.0...opencode-plugin-v0.9.1) (2026-11-11)


### Bug Fixes

* **integrations:** refuse non-terminal targets in the terminal tools ([#2176](https://github.com/no-phux/phux/issues/2176)) ([6b6a633](https://github.com/no-phux/phux/commit/6b6a6332be997d778e9ff43c2b427230e256ebad))

## [0.9.0](https://github.com/no-phux/phux/compare/opencode-plugin-v0.8.1...opencode-plugin-v0.9.0) (2026-11-10)


### Features

* **integrations:** list and read every resource kind ([#2160](https://github.com/no-phux/phux/issues/2160)) ([4edc3bd](https://github.com/no-phux/phux/commit/4edc3bdfa4de57c0dffcc49fa99950a1a4c724f7))

## [0.8.1](https://github.com/no-phux/phux/compare/opencode-plugin-v0.8.0...opencode-plugin-v0.8.1) (2026-11-09)


### Bug Fixes

* **opencode:** match the shared 2.2.6 host runtime ([#2124](https://github.com/no-phux/phux/issues/2124)) ([d222d32](https://github.com/no-phux/phux/commit/d222d3228888e94e9d18a42684e3af553fa956f7))

## [0.8.0](https://github.com/no-phux/phux/compare/opencode-plugin-v0.7.1...opencode-plugin-v0.8.0) (2026-10-30)


### Features

* **opencode:** phux panes, live pane views, and agent attention in OpenCode Desktop ([#1850](https://github.com/no-phux/phux/issues/1850)) ([cd7b785](https://github.com/no-phux/phux/commit/cd7b78520203473b1a6e4529c0fa27f71350753d))

## [0.7.1](https://github.com/no-phux/phux/compare/opencode-plugin-v0.7.0...opencode-plugin-v0.7.1) (2026-10-27)


### Documentation

* use one canonical one-liner and fix protocol and windows claims ([#1797](https://github.com/no-phux/phux/issues/1797)) ([1855dda](https://github.com/no-phux/phux/commit/1855dda8c0dc4a5dd293f7cde525f2f2a60bf97b))

## [0.7.0](https://github.com/no-phux/phux/compare/opencode-plugin-v0.6.2...opencode-plugin-v0.7.0) (2026-10-22)


### Features

* **agents:** mail reaches the agent's conversation, never its terminal ([#1721](https://github.com/no-phux/phux/issues/1721)) ([b25f28e](https://github.com/no-phux/phux/commit/b25f28e02324636311892f2a16efffd4230ddd0f))

## [0.6.2](https://github.com/no-phux/phux/compare/opencode-plugin-v0.6.1...opencode-plugin-v0.6.2) (2026-10-18)

### Bug Fixes

* **opencode:** refresh Bun types and pin the paired Seroval packages to 1.6.9 while preserving OpenCode 2.0.32 and its native UI runtime versions.

## [0.6.1](https://github.com/no-phux/phux/compare/opencode-plugin-v0.6.0...opencode-plugin-v0.6.1) (2026-10-18)


### Bug Fixes

* **opencode:** align stable SDK and compile terminal companion ([#1606](https://github.com/no-phux/phux/issues/1606)) ([b0187d6](https://github.com/no-phux/phux/commit/b0187d61c3994bdb6779e8e2cc20fddc97d2109a))

## [0.6.0](https://github.com/no-phux/phux/compare/opencode-plugin-v0.5.0...opencode-plugin-v0.6.0) (2026-10-16)


### Features

* **agent:** support ACP-owned sessions across harnesses ([#1431](https://github.com/no-phux/phux/issues/1431)) ([2696d16](https://github.com/no-phux/phux/commit/2696d16a273f58da0d100dda61816f6a8d50f314))

## [0.5.0](https://github.com/no-phux/phux/compare/opencode-plugin-v0.4.0...opencode-plugin-v0.5.0) (2026-10-15)


### Features

* **opencode:** show owned terminals in sidebar ([aaacf2e](https://github.com/no-phux/phux/commit/aaacf2eb2cc590b335e2d12e06ea9c58721fab3a))

## [0.4.0](https://github.com/no-phux/phux/compare/opencode-plugin-v0.3.0...opencode-plugin-v0.4.0) (2026-10-14)


### Features

* **agent-rules:** ship verified gemini-cli, goose, and aider manifests ([5a3ed51](https://github.com/no-phux/phux/commit/5a3ed51a71a9266a36224acc00d0c9c1c7e734e5))
* **agent:** native agent transcripts over provider_raw (phux.transcript/v1, ADR-0156) ([#1106](https://github.com/no-phux/phux/issues/1106)) ([5b1c728](https://github.com/no-phux/phux/commit/5b1c728357aae676d222a96c94acfb6294d101eb))
* **integrations:** complete native terminal controls for OMP OpenCode and Pi ([7ee9fa3](https://github.com/no-phux/phux/commit/7ee9fa37f8acb3f672f10fac8dcb08d92b9341b5))
* **integrations:** publish the OpenCode, OMP and Grok integrations ([#1228](https://github.com/no-phux/phux/issues/1228)) ([c259672](https://github.com/no-phux/phux/commit/c2596722c7a6cf7ef6cedcea9632d0925b14e049))
* **opencode:** report active phux pane from V2 terminal client ([27210f1](https://github.com/no-phux/phux/commit/27210f17a3f17af137caca572208a8dad8ddd75c))


### Bug Fixes

* **agent:** classify all captured first-party agent kinds ([661af18](https://github.com/no-phux/phux/commit/661af180aad58673376a2d9de057f03a2a91937f))
* **integrations:** accept canonical v3 session inventory ([fe125b5](https://github.com/no-phux/phux/commit/fe125b5eef8b9ceeac090e1440573d7a6aa2e5db))
* **integrations:** align plugins with current harness APIs ([ddee98e](https://github.com/no-phux/phux/commit/ddee98e339e9b76fe6a2a5c62450813ff0cb4cfb))
* **integrations:** fence session adoption and support RPC selection ([6b3c3c1](https://github.com/no-phux/phux/commit/6b3c3c127ee8e6e40cb819a6bbe8093b7d4843fd))
* **integrations:** resend an agent emit the upgrade seal refused ([#1032](https://github.com/no-phux/phux/issues/1032)) ([9540d76](https://github.com/no-phux/phux/commit/9540d76c4beb8ad60366fc9c2c774da8e8fc0f95))
* **integrations:** restore Pi fleet context and hosting identity ([9f8270e](https://github.com/no-phux/phux/commit/9f8270e0b6bfc3ade63cb3e229f32952b7fa5066))
* **integrations:** stop the OpenCode plugin from hijacking the shell ([c63eec9](https://github.com/no-phux/phux/commit/c63eec9d0c155d3c87822de9dd297c782e93c048))
* **opencode:** avoid duplicate phux plugins in worktrees ([#1175](https://github.com/no-phux/phux/issues/1175)) ([d87474d](https://github.com/no-phux/phux/commit/d87474d3c3e8041644ccadeb9ac71f7fb320d18f))
* **opencode:** run the built-in shell on the selected sibling pane ([#1125](https://github.com/no-phux/phux/issues/1125)) ([4f63908](https://github.com/no-phux/phux/commit/4f639082a91ee39b34a7ecb4b9d93046022cbfa5))


### Documentation

* **agent:** describe per-pane acknowledged input admission ([93c0734](https://github.com/no-phux/phux/commit/93c0734a18a14dcd1f2fcc4c3417ad84d75d6b00))
