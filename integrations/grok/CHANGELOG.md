# Changelog

## [0.6.1](https://github.com/no-phux/phux/compare/grok-plugin-v0.6.0...grok-plugin-v0.6.1) (2027-01-02)


### Bug Fixes

* **claude:** skip lifecycle and mail hooks when Grok loads the plugin ([7d0a6c3](https://github.com/no-phux/phux/commit/7d0a6c3ec5546df760c7e3d64c0b85e2cf83b429))

## [0.6.0](https://github.com/no-phux/phux/compare/grok-plugin-v0.5.7...grok-plugin-v0.6.0) (2027-01-01)


### ⚠ BREAKING CHANGES

* **plugins:** mail through `phux chat run` is gone.

### Features

* **plugins:** move agents, creators and plugins to 2.0 ([ec68809](https://github.com/no-phux/phux/commit/ec6880997ff04fad1350f3e723c9e9576e61efa8))

## [0.5.7](https://github.com/no-phux/phux/compare/grok-plugin-v0.5.6...grok-plugin-v0.5.7) (2026-12-26)


### Bug Fixes

* **integrations:** report agents to a 2.0 server ([#3990](https://github.com/no-phux/phux/issues/3990)) ([58f5152](https://github.com/no-phux/phux/commit/58f51522d66b384c24e75dbc7c0589da191f80a9))

## [0.5.6](https://github.com/no-phux/phux/compare/grok-plugin-v0.5.5...grok-plugin-v0.5.6) (2026-12-23)


### Bug Fixes

* **integrations:** stop at a phux of another protocol and say what to update ([6d168b9](https://github.com/no-phux/phux/commit/6d168b987ad5d40145a5dc85d5c6f71dac902e74))

## [0.5.5](https://github.com/no-phux/phux/compare/grok-plugin-v0.5.4...grok-plugin-v0.5.5) (2026-12-22)


### Bug Fixes

* **agent:** an idle notification sets idle without raising an ask ([#3815](https://github.com/no-phux/phux/issues/3815)) ([f4356e4](https://github.com/no-phux/phux/commit/f4356e455d78249ccd0451b15bb4f16c8fae9eb3))
* **agent:** label Grok transcript entries with their provider ([afee0fd](https://github.com/no-phux/phux/commit/afee0fd25cb28e78690440cb38f7546f7a517aed))
* **cli:** confirm sandboxed agents through the server ([d1dfb67](https://github.com/no-phux/phux/commit/d1dfb679ac27f866d46b588a706eead0d3d402b0))
* **integrations:** report for a pane only when phux confirms it ([c1ec0af](https://github.com/no-phux/phux/commit/c1ec0af82154435ea4704a8e4d6b8a183aad133c))
* **integrations:** settle mail as its reader and keep hooks in time ([8479064](https://github.com/no-phux/phux/commit/8479064aaeddc34813fcaac8b484bb3c84d321f1))


### Documentation

* **grok:** explain how Grok treats the Claude Code plugin ([#3810](https://github.com/no-phux/phux/issues/3810)) ([b03870d](https://github.com/no-phux/phux/commit/b03870d4cf07bdd57aa76033bb91459a4ad5f47d))

## [0.5.4](https://github.com/no-phux/phux/compare/grok-plugin-v0.5.3...grok-plugin-v0.5.4) (2026-12-21)


### Documentation

* shorten the README and replace stale inventories with live references ([726b85b](https://github.com/no-phux/phux/commit/726b85b9678b23f27a9061d42667f25986664308))

## [0.5.3](https://github.com/no-phux/phux/compare/grok-plugin-v0.5.2...grok-plugin-v0.5.3) (2026-12-16)


### Bug Fixes

* **agent:** show a pane's rename label as its agent title ([#3527](https://github.com/no-phux/phux/issues/3527)) ([96f0d53](https://github.com/no-phux/phux/commit/96f0d53f2320bff475e9a00e38087307d5f50630)), closes [#3517](https://github.com/no-phux/phux/issues/3517)

## [0.5.2](https://github.com/no-phux/phux/compare/grok-plugin-v0.5.1...grok-plugin-v0.5.2) (2026-12-14)


### Bug Fixes

* **grok:** stop repeat snapshots when the registered agent changes ([e413742](https://github.com/no-phux/phux/commit/e413742ba2c8bd2051c4a7e4b927037db49f330e))

## [0.5.1](https://github.com/no-phux/phux/compare/grok-plugin-v0.5.0...grok-plugin-v0.5.1) (2026-12-14)


### Bug Fixes

* **grok:** scope agent snapshots to the current registration by default ([779eb2a](https://github.com/no-phux/phux/commit/779eb2a154be40927d7fb423a6285ff5ad17f1cf))

## [0.5.0](https://github.com/no-phux/phux/compare/grok-plugin-v0.4.1...grok-plugin-v0.5.0) (2026-12-13)


### Features

* **cli:** snapshot --since-agent, and skills warn about secrets in other panes ([#3418](https://github.com/no-phux/phux/issues/3418)) ([dc023cf](https://github.com/no-phux/phux/commit/dc023cf559ea7d9b93af021778adcad25d6aa807))

## [0.4.1](https://github.com/no-phux/phux/compare/grok-plugin-v0.4.0...grok-plugin-v0.4.1) (2026-12-03)


### Bug Fixes

* **share:** keep excluded files out of mv targets, the feed and the scan ([#3187](https://github.com/no-phux/phux/issues/3187)) ([447f3cb](https://github.com/no-phux/phux/commit/447f3cbfba9bb53625e0b10b84b6772812f3f8ea))

## [0.4.0](https://github.com/no-phux/phux/compare/grok-plugin-v0.3.0...grok-plugin-v0.4.0) (2026-11-24)


### Features

* **chat:** add native scoped buddy and agent conversations ([#2915](https://github.com/no-phux/phux/issues/2915)) ([7ab5109](https://github.com/no-phux/phux/commit/7ab5109b8b1f61a23ef303ca4eede66e47ac8a04))

## [0.3.0](https://github.com/no-phux/phux/compare/grok-plugin-v0.2.0...grok-plugin-v0.3.0) (2026-10-22)


### Features

* **agents:** mail reaches the agent's conversation, never its terminal ([#1721](https://github.com/no-phux/phux/issues/1721)) ([b25f28e](https://github.com/no-phux/phux/commit/b25f28e02324636311892f2a16efffd4230ddd0f))

## [0.2.0](https://github.com/no-phux/phux/compare/grok-plugin-v0.1.0...grok-plugin-v0.2.0) (2026-10-16)


### Features

* **agent:** support ACP-owned sessions across harnesses ([#1431](https://github.com/no-phux/phux/issues/1431)) ([2696d16](https://github.com/no-phux/phux/commit/2696d16a273f58da0d100dda61816f6a8d50f314))

## 0.1.0 (2026-10-14)


### Features

* **integrations:** add a Grok plugin with MCP and lifecycle hooks ([#1163](https://github.com/no-phux/phux/issues/1163)) ([f046694](https://github.com/no-phux/phux/commit/f04669400cd8862489eba58ea87ae15344c5bbc1))
