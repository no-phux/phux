# Native qualification

Run the [simulator checks](./build.md) over QUIC and WSS. Each run owns its
simulator and starts an isolated server. A private file carries the one-use
pairing link. Never put the ticket or credentials in arguments or screenshots.

## What a run proves

The simulator imports the link, confirms pairing and enrolls a Keychain
identity. On phux 2 the check activates a session through accessibility,
taps its pane and types a shell challenge through UIKit. The expected answer
is absent from the typed command. The check selects and copies the answer,
scrolls to older output and back, and captures the session list and pane at
393 and 320 points. A second launch uses saved credentials.

On phux 1.x the expected result is a visible upgrade alert naming the computer.
The check does not claim terminal access on that server.

## Evidence boundary

The simulator exercises the app's event handlers. It cannot establish physical
touch latency, power use, hardware keyboard behavior, push delivery, or
performance on a real cellular network. Check those on a device.
