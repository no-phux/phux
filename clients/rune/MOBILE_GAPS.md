# Phone limitations

See [phux on a phone](./MOBILE.md) for controls and setup.

## Android

- For apps targeting API 37, grant Local Network access in app settings
  before connecting to a private LAN address.
- The app stores a software P-256 key in Keystore-wrapped storage.
  Signing happens outside the Keystore.
- Use **Paste** on the key bar. Long-press Paste and swipe-to-dismiss
  are unavailable. Status icons can be hard to see on light backgrounds.

## iPhone

UIKit draws glass controls over Rune. They can lag a moving surface by one
frame. Rune draws the rest of the interface with opaque or frosted backgrounds.

The simulator checks navigation and activation through the accessibility
tree (`rune-reader.json`). Verify VoiceOver, Switch Control and Voice Control
on hardware. For a signed build, also check input methods, dictation,
rotation, safe areas, GPU rendering and haptics. Ad hoc installation alone
doesn't verify these or the TestFlight delivery path.

## Both platforms

Touch input tracks one finger at a time. Native pinch zoom on iOS and
trackpad scrolling are separate. Clipboard copy supports text only.
The computer picker still uses the desktop layout with larger touch targets.

## On a phux 2.0 computer

What the phone does with a 1.x computer, and not yet with one that runs
phux 2.0:

- See the splits of a tab side by side. The phone shows one pane at a time;
  a swipe sideways goes through them, with a small map of where they lie.
- Split a pane, or rename a session or a tab. New sessions and tabs can be
  made, and sessions, tabs and panes closed.
- Open the command menu from the key bar.
- See previews of the panes in the switcher.
- Read an agent's session as a chat. Its terminal shows as usual.
- Open links from the terminal, or forwarded ports.

Talk to Phux starts an agent on a paired 2.0 computer, or on one it has
linked. What you said waits half a minute for the computer. If the agent
can't start, a notice keeps your words to copy. Closing the app loses them.
