# Changelog

## [0.10.1](https://github.com/no-phux/phux/compare/claude-plugin-v0.10.0...claude-plugin-v0.10.1) (2027-01-02)


### Bug Fixes

* **claude:** skip lifecycle and mail hooks when Grok loads the plugin ([7d0a6c3](https://github.com/no-phux/phux/commit/7d0a6c3ec5546df760c7e3d64c0b85e2cf83b429))

## [0.10.0](https://github.com/no-phux/phux/compare/claude-plugin-v0.9.1...claude-plugin-v0.10.0) (2027-01-01)


### ⚠ BREAKING CHANGES

* **plugins:** mail through `phux chat run` is gone.

### Features

* **plugins:** move agents, creators and plugins to 2.0 ([ec68809](https://github.com/no-phux/phux/commit/ec6880997ff04fad1350f3e723c9e9576e61efa8))

## [0.9.1](https://github.com/no-phux/phux/compare/claude-plugin-v0.9.0...claude-plugin-v0.9.1) (2026-12-26)


### Bug Fixes

* **integrations:** report agents to a 2.0 server ([#3990](https://github.com/no-phux/phux/issues/3990)) ([58f5152](https://github.com/no-phux/phux/commit/58f51522d66b384c24e75dbc7c0589da191f80a9))

## [0.9.0](https://github.com/no-phux/phux/compare/claude-plugin-v0.8.5...claude-plugin-v0.9.0) (2026-12-25)


### Features

* **inbox:** recap a finished agent's turn with its last reply and files changed ([#3784](https://github.com/no-phux/phux/issues/3784)) ([a3092e7](https://github.com/no-phux/phux/commit/a3092e70b48cde19aaf6c20390208df877ebb579))

## [0.8.5](https://github.com/no-phux/phux/compare/claude-plugin-v0.8.4...claude-plugin-v0.8.5) (2026-12-23)


### Bug Fixes

* **claude:** tell a running Claude's person once when reporting stops ([ea5a849](https://github.com/no-phux/phux/commit/ea5a8491ea583fb8ec463db0384c93a329d0285d))
* **integrations:** stop at a phux of another protocol and say what to update ([6d168b9](https://github.com/no-phux/phux/commit/6d168b987ad5d40145a5dc85d5c6f71dac902e74))
* **work:** keep two phux versions from sending each other's keeper away in step ([2f37c9a](https://github.com/no-phux/phux/commit/2f37c9ad7ae21d6c4d4ba85e7140fbb4a8f979ad))

## [0.8.4](https://github.com/no-phux/phux/compare/claude-plugin-v0.8.3...claude-plugin-v0.8.4) (2026-12-22)


### Bug Fixes

* **agent:** an idle notification sets idle without raising an ask ([#3815](https://github.com/no-phux/phux/issues/3815)) ([f4356e4](https://github.com/no-phux/phux/commit/f4356e455d78249ccd0451b15bb4f16c8fae9eb3))
* **agent:** label Grok transcript entries with their provider ([afee0fd](https://github.com/no-phux/phux/commit/afee0fd25cb28e78690440cb38f7546f7a517aed))
* **cli:** confirm sandboxed agents through the server ([d1dfb67](https://github.com/no-phux/phux/commit/d1dfb679ac27f866d46b588a706eead0d3d402b0))
* **integrations:** report for a pane only when phux confirms it ([c1ec0af](https://github.com/no-phux/phux/commit/c1ec0af82154435ea4704a8e4d6b8a183aad133c))
* **integrations:** settle mail as its reader and keep hooks in time ([8479064](https://github.com/no-phux/phux/commit/8479064aaeddc34813fcaac8b484bb3c84d321f1))

## [0.8.3](https://github.com/no-phux/phux/compare/claude-plugin-v0.8.2...claude-plugin-v0.8.3) (2026-12-21)


### Documentation

* shorten the README and replace stale inventories with live references ([726b85b](https://github.com/no-phux/phux/commit/726b85b9678b23f27a9061d42667f25986664308))

## [0.8.2](https://github.com/no-phux/phux/compare/claude-plugin-v0.8.1...claude-plugin-v0.8.2) (2026-12-03)


### Bug Fixes

* **share:** keep excluded files out of mv targets, the feed and the scan ([#3187](https://github.com/no-phux/phux/issues/3187)) ([447f3cb](https://github.com/no-phux/phux/commit/447f3cbfba9bb53625e0b10b84b6772812f3f8ea))

## [0.8.1](https://github.com/no-phux/phux/compare/claude-plugin-v0.8.0...claude-plugin-v0.8.1) (2026-11-26)


### Refactors

* dissolve scripts/ into dev, install, packaging and tools ([#2906](https://github.com/no-phux/phux/issues/2906)) ([e128078](https://github.com/no-phux/phux/commit/e1280780a92bb8aae9a543c664be22edb5768cbf))

## [0.8.0](https://github.com/no-phux/phux/compare/claude-plugin-v0.7.3...claude-plugin-v0.8.0) (2026-11-24)


### Features

* **chat:** add native scoped buddy and agent conversations ([#2915](https://github.com/no-phux/phux/issues/2915)) ([7ab5109](https://github.com/no-phux/phux/commit/7ab5109b8b1f61a23ef303ca4eede66e47ac8a04))

## [0.7.3](https://github.com/no-phux/phux/compare/claude-plugin-v0.7.2...claude-plugin-v0.7.3) (2026-11-23)


### Performance

* **test:** verify Claude hook retry budget without sleeping ([#2873](https://github.com/no-phux/phux/issues/2873)) ([ce2b690](https://github.com/no-phux/phux/commit/ce2b690d29fbeeb2e787dc4a9ebd6a9da56b414b))

## [0.7.2](https://github.com/no-phux/phux/compare/claude-plugin-v0.7.1...claude-plugin-v0.7.2) (2026-11-11)


### Documentation

* **claude:** keep allowScripts with the claude-code pin; publish as 0.7.2 ([#2247](https://github.com/no-phux/phux/issues/2247)) ([529c323](https://github.com/no-phux/phux/commit/529c32369f34e68a69598996f4dc248e0c095e63))

## [0.7.1](https://github.com/no-phux/phux/compare/claude-plugin-v0.7.0...claude-plugin-v0.7.1) (2026-11-11)


### Bug Fixes

* **pi:** read npm 12's pack report so the release can package ([#2206](https://github.com/no-phux/phux/issues/2206)) ([57db471](https://github.com/no-phux/phux/commit/57db471be68c31324ea9fb932f83071c317e0aab))

## [0.7.0](https://github.com/no-phux/phux/compare/claude-plugin-v0.6.1...claude-plugin-v0.7.0) (2026-10-22)


### Features

* **agents:** mail reaches the agent's conversation, never its terminal ([#1721](https://github.com/no-phux/phux/issues/1721)) ([b25f28e](https://github.com/no-phux/phux/commit/b25f28e02324636311892f2a16efffd4230ddd0f))

## [0.6.1](https://github.com/no-phux/phux/compare/claude-plugin-v0.6.0...claude-plugin-v0.6.1) (2026-10-19)


### Documentation

* conserve live contracts and make historical decisions searchable ([#1643](https://github.com/no-phux/phux/issues/1643)) ([bb4e5da](https://github.com/no-phux/phux/commit/bb4e5daf69896fded96136a954377513b387e5da))

## [0.6.0](https://github.com/no-phux/phux/compare/claude-plugin-v0.5.0...claude-plugin-v0.6.0) (2026-10-16)


### Features

* **agent:** support ACP-owned sessions across harnesses ([#1431](https://github.com/no-phux/phux/issues/1431)) ([2696d16](https://github.com/no-phux/phux/commit/2696d16a273f58da0d100dda61816f6a8d50f314))

## [0.5.0](https://github.com/no-phux/phux/compare/claude-plugin-v0.4.1...claude-plugin-v0.5.0) (2026-10-09)


### Features

* **agent:** native agent transcripts over provider_raw (phux.transcript/v1, ADR-0156) ([#1106](https://github.com/no-phux/phux/issues/1106)) ([5b1c728](https://github.com/no-phux/phux/commit/5b1c728357aae676d222a96c94acfb6294d101eb))


### Bug Fixes

* **integrations:** align plugins with current harness APIs ([ddee98e](https://github.com/no-phux/phux/commit/ddee98e339e9b76fe6a2a5c62450813ff0cb4cfb))

## [0.4.1](https://github.com/no-phux/phux/compare/claude-plugin-v0.4.0...claude-plugin-v0.4.1) (2026-10-07)


### Bug Fixes

* **integrations:** resend an agent emit the upgrade seal refused ([#1032](https://github.com/no-phux/phux/issues/1032)) ([9540d76](https://github.com/no-phux/phux/commit/9540d76c4beb8ad60366fc9c2c774da8e8fc0f95))

## [0.4.0](https://github.com/no-phux/phux/compare/claude-plugin-v0.3.1...claude-plugin-v0.4.0) (2026-09-09)


### Features

* **agent:** the Claude shim reads hook payloads and feeds the agent session stream ([73ced89](https://github.com/no-phux/phux/commit/73ced893adbfa7102f20066ef35dbb44293cae44))

## [0.3.1](https://github.com/no-phux/phux/compare/claude-plugin-v0.3.0...claude-plugin-v0.3.1) (2026-09-07)


### Bug Fixes

* **ci:** retry the npm audit gates on registry outage instead of failing ([87e2257](https://github.com/no-phux/phux/commit/87e22571c5e1a9b6196691bda8198189d07d49d7))

## [0.3.0](https://github.com/no-phux/phux/compare/claude-plugin-v0.2.1...claude-plugin-v0.3.0) (2026-09-02)


### Features

* **client-ffi:** expose attached session catalog ([#494](https://github.com/no-phux/phux/issues/494)) ([72538c7](https://github.com/no-phux/phux/commit/72538c74ebbed494bedeadeff51fa41ebfc6533f))


### Bug Fixes

* **integrations:** publish npm packages through OIDC ([#496](https://github.com/no-phux/phux/issues/496)) ([6c02514](https://github.com/no-phux/phux/commit/6c02514560de4669bbf9b449036c3fe78873a856))

## [0.2.1](https://github.com/phall1/phux/compare/claude-plugin-v0.2.0...claude-plugin-v0.2.1) (2026-08-14)


### Bug Fixes

* **claude:** derive plugin test version from package ([92c5216](https://github.com/phall1/phux/commit/92c5216f7f2ca3d402742a1ede75ae84d7712db5))

## [0.2.0](https://github.com/phall1/phux/compare/claude-plugin-v0.1.0...claude-plugin-v0.2.0) (2026-08-14)


### Features

* **integrations:** ship first-class agent plugins ([1510b59](https://github.com/phall1/phux/commit/1510b591f454377d3cf5cf67d8309aa33b76502c))
