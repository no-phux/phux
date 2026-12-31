/// The character of a key for a chord with Command or Control. A layout without Latin letters, such as the Korean or
/// the Russian one, writes ㅊ or с on the key C, and Control-C there is still Control-C: such a key goes by its place.
enum KeyPlace {
    /// Those that also write a mark of ASCII where a US keyboard has a letter: Greek ";" on Q, Hebrew "/" on Q and "'"
    /// on W, Bulgarian "," on Q, Sinhala "'" on Z. By itself such a mark could be a Dvorak or a French keyboard.
    private static let marks: Set<Substring> = ["el", "he", "bg", "si"]

    /// `usage` is the key's number in the USB table, and `language` that of the layout.
    static func character(_ written: String, usage: Int, language: String?) -> String {
        guard let place = us(usage) else { return written }
        // A dead key writes nothing yet.
        guard !written.isEmpty, written.utf8.allSatisfy({ $0 < 0x80 }) else { return place }
        let mark = (4...29).contains(usage) && !written.contains(where: \.isLetter)
        return mark && marks.contains(language?.prefix { $0 != "-" && $0 != "_" } ?? "") ? place : written
    }

    /// What a US keyboard has there: letters, digits, and the marks around them.
    private static func us(_ usage: Int) -> String? {
        let keys = Array("abcdefghijklmnopqrstuvwxyz1234567890"), marks = Array(#"-=[]\\;'`,./"#)
        switch usage {
        case 4...39: return String(keys[usage - 4])
        case 45...56: return String(marks[usage - 45])
        default: return nil
        }
    }
}
