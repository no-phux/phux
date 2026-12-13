**Phux Rune 0.1.93**: native conversations and dependable session switches.

This includes the changes from the unpublished 0.1.92 candidate.

- Continue an OpenCode conversation on the paired phone: send, stop and answer a question without typing into its terminal.
- Open existing OpenCode conversations from Sessions and the sidebar; find them after a rename without losing unfinished input.
- Find OpenCode setup from Sessions search before first use, with in-app guidance for enabling or turning off the preview.
- Read desktop sessions and panes as one compact hierarchy, with clearer attention states and better narrow-window detail.
- Wait for an AppleScript or Shortcuts session switch to finish before reporting success.
- Keep document-renderer output bounded while other processes start on macOS.
- Keep Sessions search results steady, with room for large names and clearer connection progress on compact phones.
- Preserve each tab's zoom across navigation, splits, closes and reconnects.
- Reconnect sooner after a recovering host completes its handshake, while repeated failures still back off.
- Keep native iOS builds compatible with desktop Lua support.
- Protect password prompts with secure keyboard entry; make native setup sheets and alerts follow the app's appearance.
- Include desktop Lua actions, native Quick Look and file links, and clearer rebound keys in the command palette.
