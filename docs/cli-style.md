---
group: internals
order: 6
---

# CLI style

How `phux` talks: shared words, help pages, errors and human output. Most
rules are checked by tests, named beside them.

## Words

- One word per thing: **session**, **tab**, **pane**, **host**. Never call a
  tab a window or group, or a pane a member, terminal or resource, in prose.
  Shared and retired words (with allowed phrases) live in
  `crates/phux-design/tokens/src/vocabulary.json`. Tests:
  `help_says_tab_and_pane` (help pages),
  `tool_text_uses_the_tab_and_pane_vocabulary` (MCP tools),
  `registry_text_uses_the_tab_and_pane_vocabulary` (actions), and the
  `words` gate of `just docs-check` (start, connect, customize and automate
  pages, plus the Rune README). Rune's copy also has
  `rune_speaks_plainly_and_in_phux_words`
  (`clients/rune/tests/policy/copy.rs`), which says **host**, not machine,
  and excludes server jargon (receipt, epoch, incarnation). The `jargon`
  gate keeps start and connect pages free of internal terms; author pages
  opt out with `audience: authors`.
- Typed syntax keeps its spelling in a code span: `group:ID`, `select-tab`,
  `--role satellite`; word checks skip code spans.
- No internal names in help: schema ids, capability flags, ticket ids, ADR
  numbers, crate names, protocol jargon. Say what it does. Test:
  `help_leaks_no_internal_ids`.
- Before adding a command or concept, check whether an existing word covers
  it.

## Help pages

- The root page (`phux -h`, `phux --help`, `phux help`) is the short Start
  here list of at most 12 commands; `--help` ends with Learn more topics.
  `phux help all` lists every command in named groups with global options,
  which the reference's root section prints. Tests:
  `root_page_is_the_start_page_and_points_at_the_rest`,
  `help_all_has_one_complete_grouped_inventory`.
- Every command page has Examples after the flags, and every example parses.
  Test: `every_visible_verb_has_examples_that_parse`.
- Every `--json` flag shares one doc string pointing at `phux help json`
  (test: `every_json_flag_says_the_same_thing`); `--remote` takes `<HOST>`
  and points at `phux help remote`.
- Every leaf command takes `--json`, unless interactive, a byte stream, a
  long-running process, or always JSON; those are listed with reasons in
  `crates/phux/src/help_inventory/json_inventory.rs`. Test:
  `every_leaf_offers_json_or_is_exempt`.
- Time-valued flags take `<DURATION>`, parsed by
  `commands::duration::DurationArg`: `750ms`, `30s`, `10m`, `2h`, `30d`, a
  run (`1h30m`), or a bare number in the flag's historical unit (stated in
  its help). Bounds belong to the type; out-of-range is a usage error. On a
  waiting verb `--timeout 0` checks once; `phux run --timeout 0` means no
  limit. Test: `time_flags_take_one_duration_grammar`.
- Every page below the root repeats one global flags block, one unwrapped
  line per flag: `--socket` and `--color`. Test:
  `every_page_carries_the_same_global_block`.
- Every page and topic fits 80 columns. Test:
  `every_page_and_topic_fits_eighty_columns`.
- A summary is one short, unpunctuated, uppercase-first sentence; a long
  page opens with it. Tests: `command_summaries_are_short_and_unpunctuated`,
  `long_pages_open_with_the_summary`.
- Overlapping commands each name the other in a "See also" line. Test:
  `overlapping_verbs_say_see_also`.

## Errors

- Missing target exits 1; usage mistakes exit 2 (`phux help exit-codes` has
  the table). Advice follows on its own line as `hint:`.
- Under `--json` nothing is prose. A failure leaves stdout empty and writes
  one error document to stderr. `error!`, `warn!` and `hint!` are held until
  the verb ends: an unreported failure becomes a `cli_error` document, and
  held warnings ride along as `warnings`. A prose answer uses
  `output::prose_as_json`: `{"command":…,"ok":true,"lines":[…]}`. Test:
  `json_error_contract_holds_for_every_json_verb`, against a dead socket.
- Values quote one way, `'value'`, through `output::quoted`, escaping control
  and bidi characters. The server, MCP tools and config findings use
  `phux_protocol::text::quoted`.
- Never show Rust `Debug` text (`{:?}`) or raw parser messages in errors or
  success lines; say what was expected ("expected a whole number"). Test:
  `crates/phux/src/tests/debug_format.rs`, which also scans MCP tool errors,
  config findings and server refusals; Rune's copy policy checks the app's.
- Name the real problem first: a missing session before "this needs a
  terminal".
- Typo suggestions run best match first, include visible aliases and help
  topics, and leave out hidden commands. Two-letter names are suggested only
  for words at most one letter longer (`crates/phux/src/parse_hints.rs`).

## Human output

- Lists are tables with a header row and aligned columns through
  `human::Table`; counts are right-aligned, empty columns dropped.
- Facts are key/value lines with human labels, never snake_case, through
  `human::key_values`. Names holding whitespace or quotes are quoted
  (`human::name_cell`).
- ✓ means fine; anything denied or degraded gets the warning mark and a hint.
- Sentence case: "All checks passed".
- Say what a number measures: "Serving since … (across upgrades)" and "Process
  uptime" are different clocks.
- Creation prints only its id when stdout isn't a terminal, so
  `P=$(phux spawn ...)` captures `@7`; on a terminal it prints the sentence
  and next command (`created!` in `crates/phux/src/output.rs`).
- A list collapses or truncates for a person only on a terminal; a pipe gets
  every row, and `-q` prints bare names, one per line (`phux ls -q`).
- Colour follows `--color auto|always|never`. With `auto`, a terminal is
  coloured unless non-empty `NO_COLOR`, `CLICOLOR=0`, or `TERM=dumb` says
  not; `CLICOLOR_FORCE` (non-empty, not `0`) colours a pipe, though
  `NO_COLOR` and `TERM=dumb` still win. `always` and `never` override every
  colour variable. Every coloured stream uses `output::color_enabled`.
- `--json` output is a contract; human-output changes never alter it.
