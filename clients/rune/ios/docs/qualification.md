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

Over QUIC the app then opens once more as it does for a person. An XCUITest
(`ios/UITests`) taps the paperclip, the system's menu and its photo picker, for
a HEIC photo, a video, and one over the 48 MB that the app may send, which it
makes smaller first. The run reads all three files on the server and their
places in the pane. A library in iCloud and the camera need a real phone.

On phux 1.x the expected result is a visible upgrade alert naming the computer.
The check does not claim terminal access on that server.

## Evidence boundary

The simulator exercises the app's event handlers. It cannot establish physical
touch latency, power use, hardware keyboard behavior, push delivery, or
performance on a real cellular network. Check those on a device.
