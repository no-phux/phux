Build the phone library from the repository root on a Mac with Xcode:

```sh
bun tools/src/blood/phone.ts ios-sim-arm64 "$PWD/target/phone/simulator"
bun tools/src/blood/phone.ts ios-arm64 "$PWD/target/phone/device"
```

Each directory gets `BloodPhone.h` and `libBloodPhone.a`. The runtime prefix
`phone` keeps the library independent of other Blood runtimes in the app.

The session lives in `blood/web/web.blood`. Serialize calls on the same
thread. Use `phux_open` once, `phux_hear` for each complete server frame,
and `phux_step` after input or when `phux_wait` expires. Drain each output
with `phux_size` and `phux_take`. Release the handle with `phux_close`.

Pass keyboard text as UTF-8 to `phux_phone_text`. Pass accessory taps to
`phux_phone_action` with one of these numbers:

* 0 reads the modifiers, 1 toggles Ctrl, 2 toggles Alt, 3 clears both.
* 4 sends Escape, 5 Tab, 6 Left, 7 Down, 8 Up, 9 Right.
* 10 sends Enter, 11 Backspace, 12 Home, 13 End, 14 Page Up, 15 Page Down.

Both calls return the modifiers still held for this session (Ctrl bit 1,
Alt bit 2). A key consumes them. `phux_type` takes raw terminal bytes for
mouse reports, focus and bracketed paste, leaving the modifiers alone.

`phux_phone_old` identifies an older peer after a version refusal.
`phux_phone_sessions` returns the size of the UTF-8 JSON array of
`{name, active, blocked, finished}` rows. Call with zero capacity first,
then retry with the returned size. A short buffer stays untouched.
`phux_phone_switch` accepts the UTF-8 name of another listed session when
the greeting allows rearranging sessions. On success, step the client and
handle the usual `ELSEWHERE` flag.
