---
group: internals
order: 6
---

# CLI style

How `phux` talks: the words, help pages, errors and human output every
command shares. Most of these rules are checked by tests, which are named
beside each rule. Pull requests are reviewed against the rest.

## Words

- One word for each thing: **session**, **tab**, **pane**, **host**.
  Never call a tab a window or group, or a pane a member, terminal or
  resource, in prose. The shared words, and the retired ones with the
  phrases where a window or group means something else, live in
  `crates/phux-design/tokens/src/vocabulary.json`. Tests:
  `help_says_tab_and_pane` (`phux --help`),
  `tool_text_uses_the_tab_and_pane_vocabulary` (MCP tools),
  `registry_text_uses_the_tab_and_pane_vocabulary` (actions), and the
  `words` gate of `just docs-check` (start, connect, customize and
  automate pages, and the Rune README); Rune's toasts, labels and dialogs:
  `rune_speaks_plainly_and_in_phux_words` (`clients/rune/tests/policy/copy.rs`),
  which also says **host**, not machine, and keeps server jargon (receipt,
  epoch, incarnation) out. The `jargon` gate keeps start and
  connect pages free of internal terms; a page for extension authors opts
  out with `audience: authors`.
- Syntax you type keeps its spelling, in a code span: `group:ID`,
  `select-tab`, `--role satellite`. The word checks skip code spans.
- No internal names in help: schema ids, capability flags, ticket ids,
  ADR numbers, crate names, protocol jargon. Say what the thing does.
  Test: `help_leaks_no_internal_ids`.
- Before adding a command or a concept, check whether an existing word
  already covers it.

## Help pages

- The root page (`phux -h`, `phux --help`, `phux help`) is the short
  Start here list of at most 12 commands; `--help` ends with the Learn
  more topics. `phux help all` lists every command in named groups, with
  the global options, and the reference's root section prints it.
  Tests: `root_page_is_the_start_page_and_points_at_the_rest`,
  `help_all_has_one_complete_grouped_inventory`.
- Every command page has an Examples section after the flags, and every
  example parses.
- Every `--json` flag uses the same doc string, which points at
  `phux help json`. `--remote` takes `<HOST>` and points at
  `phux help remote`.
- Every leaf command takes `--json`, unless it is interactive, a byte
  stream or a long-running process, or only ever prints JSON; those are
  listed, each with why, in `crates/phux/src/help_inventory/json_inventory.rs`.
  Test: `every_leaf_offers_json_or_is_exempt`.
- Every flag that takes an amount of time takes `<DURATION>`, parsed by
  `commands::duration::DurationArg`: `750ms`, `30s`, `10m`, `2h`, `30d`,
  a run of them (`1h30m`), or a bare number in the unit the flag always
  took (its help says which). Bounds belong to the type, so an
  out-of-range value is a usage error. On a waiting verb, `--timeout 0`
  checks once; `phux run --timeout 0` keeps its old meaning, no limit.
  Test: `time_flags_take_one_duration_grammar`.
- Global flags appear in one block, one line per flag: `--socket` and
  `--color`.
- Every page and topic fits 80 columns.
- A short summary has no trailing period. A long page opens with that
  summary.
- Two commands that overlap each say which to use, in a "See also" line.

## Errors

- A target that does not exist exits 1. Usage mistakes exit 2. The full
  table is `phux help exit-codes`.
- Advice follows the error on its own line, as `hint:`.
- Under `--json` nothing is prose. A failure leaves stdout empty and
  writes one error document to stderr. `error!`, `warn!` and `hint!` are
  held until the verb ends: an unreported failure becomes a `cli_error`
  document, and held warnings ride along as `warnings`.
  A verb whose answer is a few lines of prose runs through
  `output::prose_as_json`, which turns its stdout into
  `{"command":…,"ok":true,"lines":[…]}`.
  Test: `json_error_contract_holds_for_every_json_verb`, which runs every
  `--json` verb against a dead socket.
- Values are quoted one way, `'value'`, through `output::quoted`, which
  escapes control and bidi characters. The server, the MCP tools and
  config findings use the same helper, `phux_protocol::text::quoted`.
- Never show Rust `Debug` text (`{:?}`) or a raw parser message, in an
  error or in a success line. Say what was expected ("expected a whole
  number"). Test: `crates/phux/src/tests/debug_format.rs`, which also
  scans MCP tool errors, config findings and server refusals; Rune's
  copy policy (above) checks the app's own.
- Name the real problem first. A missing session comes before "this
  needs a terminal".
- Typo suggestions run best match first and leave out aliases and
  hidden commands. A two-letter name is suggested only for a word at
  most one letter longer (`crates/phux/src/parse_hints.rs`).

## Human output

- Lists are tables with a header row and aligned columns, through
  `human::Table`. Counts are right-aligned and empty columns are dropped.
- Facts are key/value lines with human labels, never snake_case,
  through `human::key_values`.
- A name holding whitespace or a quote is printed quoted
  (`human::name_cell`).
- ✓ means fine. Anything denied or degraded gets the warning mark and a
  hint.
- Sentence case: "All checks passed".
- Say what a number measures: "Serving since … (across upgrades)" and
  "Process uptime" are different clocks.
- A verb that creates something prints only its id when stdout is not
  a terminal, so `P=$(phux spawn ...)` captures `@7`. On a terminal it
  prints the sentence, with the next command to run. Use `created!`
  (`crates/phux/src/output.rs`).
- A list that collapses or truncates for a person does so only on a
  terminal. A pipe gets every row, and `-q` prints bare names, one per
  line (`phux ls -q`).
- Colour follows `--color auto|always|never`. With `auto`, a terminal is
  coloured unless `NO_COLOR`, `CLICOLOR=0` or `TERM=dumb` says not;
  `--color=always` wins over all of them. Every coloured stream goes
  through `output::color_enabled`.
- `--json` output is a contract. A human-output change never changes it.
