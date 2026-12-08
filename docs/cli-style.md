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
  resource, in prose. The shared words live in
  `crates/phux-design/tokens/src/vocabulary.json`.
  Test: `help_says_tab_and_pane` (`crates/phux/src/help_inventory/pages.rs`);
  Rune's toasts, labels and dialogs: `rune_speaks_plainly_and_in_phux_words`
  (`clients/rune/tests/policy/copy.rs`), which also says **host**, not
  machine, and keeps server jargon (receipt, epoch, incarnation) out.
- Syntax you type keeps its spelling, in a code span: `group:ID`,
  `new-window`, `--role satellite`. The word checks skip code spans.
- No internal names in help: schema ids, capability flags, ticket ids,
  ADR numbers, crate names, protocol jargon. Say what the thing does.
  Test: `help_leaks_no_internal_ids`.
- Before adding a command or a concept, check whether an existing word
  already covers it.

## Help pages

- The root page lists about 45 commands in named groups. Every other
  command is `surface = "extended"`: it keeps its page and completions,
  and `phux help all` lists it.
  Tests: `root_page_lists_the_core_verbs_and_points_at_the_rest`,
  `help_all_has_one_complete_grouped_inventory`.
- Every command page has an Examples section after the flags, and every
  example parses.
- Every `--json` flag uses the same doc string, which points at
  `phux help json`. `--remote` takes `<HOST>` and points at
  `phux help remote`.
- Global flags appear in one block, one line per flag.
- Every page and topic fits 80 columns.
- A short summary has no trailing period. A long page opens with that
  summary.
- Two commands that overlap each say which to use, in a "See also" line.

## Errors

- A target that does not exist exits 1. Usage mistakes exit 2. The full
  table is `phux help exit-codes`.
- Advice follows the error on its own line, as `hint:`.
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
- `--json` output is a contract. A human-output change never changes it.
