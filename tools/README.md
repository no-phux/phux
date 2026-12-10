# tools

phux's build and CI logic in one TypeScript package on the pinned Bun. Run
`bun tools/main.ts` for the command list and `just tools-check` to validate it.

- `main.ts` registers commands exported from `src/<area>/commands.ts`; shared
  helpers live in `src/lib/`.
- Runtime dependency isolation, module-mock bans, Bun CI setup, and `Command`
  contracts are enforced by `oxlint.config.ts` and `src/policy/*.test.ts`.
- **Shell stays shell:** a recipe or workflow step that only sequences other
  programs stays in shell/just rather than moving here.
