import CoreGraphics

struct Insets { var top = 59.0, left = 0.0, bottom = 34.0, right = 0.0 }

/// An iPhone's screen, with what `attachFrom` asks of the surface.
struct Surface {
    let bounds = CGRect(x: 0, y: 0, width: 402, height: 874)
    let safeAreaInsets = Insets()
    let keyboardRoom: CGFloat
    ATTACH_FROM
}

let keyboard: CGFloat = 336
let row = Surface(keyboardRoom: keyboard).attachFrom
precondition(row == CGRect(x: 8, y: 486, width: 44, height: 44), "the row of keys opens it from the paperclip")

// The More menu put the keyboard away, and it comes back while the menu of photos and files is open. There must be
// room for its four lines between the button and the keyboard.
for room in [0.0, 34.0] {
    let more = Surface(keyboardRoom: room).attachFrom
    precondition(more.maxY + 4 * 52 < 874 - keyboard, "the keyboard would come over the menu that opens at \(more)")
    precondition(more.minY >= 59 && more.maxX <= 402, "\(more) is not on the screen")
}
