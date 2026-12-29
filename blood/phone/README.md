# phux on a phone

The state and the drawing of the [desktop app](../desktop/README.md), laid out
for one hand, behind the C interface of `phone.blood`. The phone's own app
gives it touches, keys, sizes, time and connections, and carries out what
`edge.blood` orders. On the iPhone that is
[`Hand*.swift`](../../clients/rune/ios/README.md#the-native-client).

Build the library on a Mac with Xcode:

```sh
bun tools/src/blood/phone.ts ios-sim-arm64 "$PWD/target/phone/simulator" phone
```

## Missing

Before it is the first view of the app:

- approvals
- the system's text size
- pairing and the full workspace from the list

After that:

- signing in to a computer over ssh
- ports of another computer
- actions of plugins, and Lua
- screenshots, and picking photos and files
- dictation and agents' own screens, which the full workspace has
