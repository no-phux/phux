# Navigation identity marks

Monochrome SVG marks that name a pane's program or agent in the sidebar.

- `claude`, `codex`, `opencode`, `grok`, `pi`, `gemini`, `copilot`, `amp`,
  `goose`, `cline`, `cursor`, `kimi`, `qwen`, `mistral` and `ollama` are from
  [@lobehub/icons](https://github.com/lobehub/lobe-icons), MIT © 2023 LobeHub;
  `LICENSE` applies to these.
- `vim`, `neovim`, `helix`, `tmux`, `bash`, `zsh`, `htop`, `firefox`,
  `chrome`, `brave`, `safari`, `opera`, `arc`, `youtube`, `twitch`,
  `netflix`, `plex`, `kodi`, `quicktime`, `mpv`, `obsidian`, `figma` and `zed`
  are from [Simple Icons](https://simpleicons.org), CC0 1.0 (public domain
  dedication). Brand names and marks belong to their owners.

They are bundled, fixed identity marks, not runtime SVG loading. Each file
is normalised to a 24-point viewBox with `fill="currentColor"`. Blood uses the
agent or foreground program reported by the server. Run
`uv run packaging/blood-desktop/marks.py` from the repository root to rebuild
the bundled desktop font. Normal builds use the checked-in font.
