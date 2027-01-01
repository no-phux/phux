# Changelog

## Unreleased

### Features

* Use the phux MCP server's tool and argument names: `phux_ls`, `phux_agent_list`,
  `phux_new`, `timeout_secs` and `retain_secs`. The old names `phux_list`,
  `phux_panes`, `phux_create`, `timeout_seconds` and `retain_seconds` still work,
  marked deprecated, until 0.10.0 removes them.

* Stream bounded native conversations from terminal-started OMP, including replies,
  visible thinking and tool progress, through the existing AgentSession transport.
* Replay the selected branch on startup and replace the stream on idle tree
  navigation so native clients do not retain abandoned replies.
* Honor `PHUX_AGENT_TRANSCRIPT=0` and opt-in `full` tool output using the shared
  Pi/OMP transcript mapper.

## [0.10.0](https://github.com/no-phux/phux/compare/omp-extension-v0.9.5...omp-extension-v0.10.0) (2027-01-01)


### ⚠ BREAKING CHANGES

* **plugins:** mail through `phux chat run` is gone.

### Features

* **plugins:** move agents, creators and plugins to 2.0 ([ec68809](https://github.com/no-phux/phux/commit/ec6880997ff04fad1350f3e723c9e9576e61efa8))

## [0.9.5](https://github.com/no-phux/phux/compare/omp-extension-v0.9.4...omp-extension-v0.9.5) (2026-12-26)


### Bug Fixes

* **integrations:** report agents to a 2.0 server ([#3990](https://github.com/no-phux/phux/issues/3990)) ([58f5152](https://github.com/no-phux/phux/commit/58f51522d66b384c24e75dbc7c0589da191f80a9))

## [0.9.4](https://github.com/no-phux/phux/compare/omp-extension-v0.9.3...omp-extension-v0.9.4) (2026-12-25)


### Build System

* move to bun 1.5.0, just 1.60.0 and usage 7.7.0 ([#3945](https://github.com/no-phux/phux/issues/3945)) ([4f86f99](https://github.com/no-phux/phux/commit/4f86f99a5139b7a7d6d1c80e985bb868d9fd930f))

## [0.9.3](https://github.com/no-phux/phux/compare/omp-extension-v0.9.2...omp-extension-v0.9.3) (2026-12-23)


### Bug Fixes

* **integrations:** stop at a phux of another protocol and say what to update ([6d168b9](https://github.com/no-phux/phux/commit/6d168b987ad5d40145a5dc85d5c6f71dac902e74))

## [0.9.2](https://github.com/no-phux/phux/compare/omp-extension-v0.9.1...omp-extension-v0.9.2) (2026-12-22)


### Bug Fixes

* **integrations:** report for a pane only when phux confirms it ([c1ec0af](https://github.com/no-phux/phux/commit/c1ec0af82154435ea4704a8e4d6b8a183aad133c))

## [0.9.1](https://github.com/no-phux/phux/compare/omp-extension-v0.9.0...omp-extension-v0.9.1) (2026-12-21)


### Documentation

* shorten the README and replace stale inventories with live references ([726b85b](https://github.com/no-phux/phux/commit/726b85b9678b23f27a9061d42667f25986664308))

## [0.9.0](https://github.com/no-phux/phux/compare/omp-extension-v0.8.0...omp-extension-v0.9.0) (2026-12-20)


### Features

* **runtime:** use the MCP tool and argument names, with the old names as aliases ([#3735](https://github.com/no-phux/phux/issues/3735)) ([374aff2](https://github.com/no-phux/phux/commit/374aff27d0bf1db040bfa1e5d7b50bb1168ec36e))

## [0.8.0](https://github.com/no-phux/phux/compare/omp-extension-v0.7.2...omp-extension-v0.8.0) (2026-12-13)


### Features

* **mail:** recover interrupted deliveries and integrate Codex and Rex ([09ba562](https://github.com/no-phux/phux/commit/09ba5620600e6cda430e886a79a0284c64941c80))

## [0.7.2](https://github.com/no-phux/phux/compare/omp-extension-v0.7.1...omp-extension-v0.7.2) (2026-12-03)


### Bug Fixes

* **share:** keep excluded files out of mv targets, the feed and the scan ([#3187](https://github.com/no-phux/phux/issues/3187)) ([447f3cb](https://github.com/no-phux/phux/commit/447f3cbfba9bb53625e0b10b84b6772812f3f8ea))

## [0.7.1](https://github.com/no-phux/phux/compare/omp-extension-v0.7.0...omp-extension-v0.7.1) (2026-11-29)


### Refactors

* **integrations:** share mail and ownership logic ([#3095](https://github.com/no-phux/phux/issues/3095)) ([2f90a69](https://github.com/no-phux/phux/commit/2f90a69eff888afc0fb2660a58dad3a03c36a619))

## [0.7.0](https://github.com/no-phux/phux/compare/omp-extension-v0.6.0...omp-extension-v0.7.0) (2026-11-24)


### Features

* **chat:** add native scoped buddy and agent conversations ([#2915](https://github.com/no-phux/phux/issues/2915)) ([7ab5109](https://github.com/no-phux/phux/commit/7ab5109b8b1f61a23ef303ca4eede66e47ac8a04))

## [0.6.0](https://github.com/no-phux/phux/compare/omp-extension-v0.5.1...omp-extension-v0.6.0) (2026-11-14)


### Features

* **agent:** unique %name per agent pane, and opencode 1.x support ([#2485](https://github.com/no-phux/phux/issues/2485)) ([93a0b48](https://github.com/no-phux/phux/commit/93a0b4857619fd5023625e771df2bed675cc26ac))

## [0.5.1](https://github.com/no-phux/phux/compare/omp-extension-v0.5.0...omp-extension-v0.5.1) (2026-11-11)


### Bug Fixes

* **integrations:** refuse non-terminal targets in the terminal tools ([#2176](https://github.com/no-phux/phux/issues/2176)) ([6b6a633](https://github.com/no-phux/phux/commit/6b6a6332be997d778e9ff43c2b427230e256ebad))

## [0.5.0](https://github.com/no-phux/phux/compare/omp-extension-v0.4.1...omp-extension-v0.5.0) (2026-11-10)


### Features

* **integrations:** list and read every resource kind ([#2160](https://github.com/no-phux/phux/issues/2160)) ([4edc3bd](https://github.com/no-phux/phux/commit/4edc3bdfa4de57c0dffcc49fa99950a1a4c724f7))

## [0.4.1](https://github.com/no-phux/phux/compare/omp-extension-v0.4.0...omp-extension-v0.4.1) (2026-10-27)


### Documentation

* use one canonical one-liner and fix protocol and windows claims ([#1797](https://github.com/no-phux/phux/issues/1797)) ([1855dda](https://github.com/no-phux/phux/commit/1855dda8c0dc4a5dd293f7cde525f2f2a60bf97b))

## [0.4.0](https://github.com/no-phux/phux/compare/omp-extension-v0.3.1...omp-extension-v0.4.0) (2026-10-22)


### Features

* **agents:** mail reaches the agent's conversation, never its terminal ([#1721](https://github.com/no-phux/phux/issues/1721)) ([b25f28e](https://github.com/no-phux/phux/commit/b25f28e02324636311892f2a16efffd4230ddd0f))

## [0.3.1](https://github.com/no-phux/phux/compare/omp-extension-v0.3.0...omp-extension-v0.3.1) (2026-10-19)


### Documentation

* conserve live contracts and make historical decisions searchable ([#1643](https://github.com/no-phux/phux/issues/1643)) ([bb4e5da](https://github.com/no-phux/phux/commit/bb4e5daf69896fded96136a954377513b387e5da))

## [0.3.0](https://github.com/no-phux/phux/compare/omp-extension-v0.2.0...omp-extension-v0.3.0) (2026-10-16)


### Features

* **agent:** support ACP-owned sessions across harnesses ([#1431](https://github.com/no-phux/phux/issues/1431)) ([2696d16](https://github.com/no-phux/phux/commit/2696d16a273f58da0d100dda61816f6a8d50f314))

## [0.2.0](https://github.com/no-phux/phux/compare/omp-extension-v0.1.0...omp-extension-v0.2.0) (2026-10-15)


### Features

* **native:** read terminal omp conversations in gpui ([#1375](https://github.com/no-phux/phux/issues/1375)) ([2d267e7](https://github.com/no-phux/phux/commit/2d267e7a9ac331e91dab44afde9d7dddee64e0d7))
## 0.1.0 (2026-10-14)


### Features

* **integrations:** complete native terminal controls for OMP OpenCode and Pi ([7ee9fa3](https://github.com/no-phux/phux/commit/7ee9fa37f8acb3f672f10fac8dcb08d92b9341b5))
* **integrations:** publish the OpenCode, OMP and Grok integrations ([#1228](https://github.com/no-phux/phux/issues/1228)) ([c259672](https://github.com/no-phux/phux/commit/c2596722c7a6cf7ef6cedcea9632d0925b14e049))
* **omp:** report host-bound native session lifecycle ([2a261d2](https://github.com/no-phux/phux/commit/2a261d2c35c86ae38ebcd1c529c24c3eebf3cb74))


### Bug Fixes

* **integrations:** align plugins with current harness APIs ([ddee98e](https://github.com/no-phux/phux/commit/ddee98e339e9b76fe6a2a5c62450813ff0cb4cfb))
* **omp:** fence lifecycle causality and preserve approval state ([b53bdca](https://github.com/no-phux/phux/commit/b53bdca8d3e6cd825d83c9c12589920d73df354e))
* **omp:** initialize cold unbound native identities safely ([add1a5c](https://github.com/no-phux/phux/commit/add1a5ce918bd01e24e3f40342803bef4b1f76b6))
* **omp:** keep reporting when input is queued into a busy run ([b718618](https://github.com/no-phux/phux/commit/b71861826a51526e75fd3d5d2846391db37c3d67))
* **omp:** pin the post-end tool delivery the lifecycle smoke assumed away ([c420325](https://github.com/no-phux/phux/commit/c420325c806178b688a71350f271ed8e3531168d))
