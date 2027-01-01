import Foundation

/// The Hangul at the end of what was typed into the terminal, and what a new text of it is as Backspaces and letters.
struct TypedHangul {
    /// More of it than the first is cut to the second, where syllables still change.
    private static let most = 64, least = 8
    private static let hangul: [ClosedRange<UInt32>] = [0x1100...0x11FF, 0x3131...0x318E, 0xAC00...0xD7A3]
    private(set) var text = ""

    mutating func take(_ now: String) -> (erased: Int, added: String) {
        let (old, all) = (Array(text.unicodeScalars), Array(now.unicodeScalars))
        let same = zip(old, all).prefix { $0 == $1 }.count
        var end = all.count
        while end > 0, Self.hangul.contains(where: { $0.contains(all[end - 1].value) }) { end -= 1 }
        let kept = all[end...]
        text = Self.string(kept.count > Self.most ? kept.suffix(Self.least) : kept)
        return (old.count - same, Self.string(all[same...]))
    }

    private static func string(_ scalars: ArraySlice<Unicode.Scalar>) -> String {
        var view = String.UnicodeScalarView()
        view.append(contentsOf: scalars)
        return String(view)
    }
}
