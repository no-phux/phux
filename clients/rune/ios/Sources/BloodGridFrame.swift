import Foundation

/// One Screen.show message. Cluster indices are local to this message, so resolve
/// them before the grid keeps individual rows from different frames.
struct BloodGridFrame {
    struct Cell {
        let text: String
        let foreground, background, underline, marks: UInt32

        var visibleText: String {
            if text.isEmpty { return "" } // trailing half of a wide glyph
            if marks & 64 != 0 || text.unicodeScalars.first?.value == 0x10eeee { return " " }
            return text
        }
    }

    let cols, rows, cursor, shape: Int
    let changed: [Int: [Cell]]

    init?(_ data: Data) {
        guard let frame = data.withUnsafeBytes(Self.decode) else { return nil }
        self = frame
    }

    private init(cols: Int, rows: Int, cursor: Int, shape: Int, changed: [Int: [Cell]]) {
        self.cols = cols
        self.rows = rows
        self.cursor = cursor
        self.shape = shape
        self.changed = changed
    }

    private static func clusters(_ bytes: UnsafeRawBufferPointer, limit: Int) -> [String]? {
        var offset = 0
        func length() -> Int? {
            guard offset <= bytes.count - 4 else { return nil }
            defer { offset += 4 }
            return Int(UInt32(littleEndian: bytes.loadUnaligned(fromByteOffset: offset, as: UInt32.self)))
        }
        guard let clusterCount = length(), clusterCount <= limit else { return nil }
        var texts = [String]()
        for _ in 0..<clusterCount {
            guard let size = length(), size <= bytes.count - offset,
                  let text = String(bytes: bytes[offset..<(offset + size)], encoding: .utf8)
            else { return nil }
            texts.append(text)
            offset += size
        }
        return offset == bytes.count ? texts : nil
    }

    private static func validGeometry(cols: Int, rows: Int, cursor: Int, changedRows: Int) -> Bool {
        // Bound both dimensions before multiplying untrusted 32-bit values.
        guard (1...4096).contains(cols), (1...4096).contains(rows) else { return false }
        let capacity = cols * rows
        return capacity <= 1_048_576 && cursor <= capacity && changedRows <= rows
    }

    private static func decode(_ bytes: UnsafeRawBufferPointer) -> Self? {
        var offset = 0
        func word() -> UInt32 {
            defer { offset += 4 }
            return UInt32(littleEndian: bytes.loadUnaligned(fromByteOffset: offset, as: UInt32.self))
        }
        guard bytes.count >= 24 else { return nil }
        let cols = Int(word()), rows = Int(word()), cursor = Int(word())
        let shape = Int(word()), count = Int(word())
        guard validGeometry(cols: cols, rows: rows, cursor: cursor, changedRows: count) else { return nil }

        // Check the complete fixed-width region before reading any row.
        let end = offset + count * (4 + 20 * cols)
        guard end <= bytes.count,
              let texts = clusters(UnsafeRawBufferPointer(rebasing: bytes[end...]), limit: count * cols)
        else { return nil }
        var changed = [Int: [Cell]]()
        for _ in 0..<count {
            let y = Int(word())
            guard y < rows, changed[y] == nil else { return nil }
            var cells = [Cell]()
            cells.reserveCapacity(cols)
            for _ in 0..<cols {
                guard let text = glyph(word(), texts) else { return nil }
                cells.append(Cell(text: text, foreground: word(), background: word(),
                                  underline: word(), marks: word()))
            }
            changed[y] = cells
        }
        return Self(cols: cols, rows: rows, cursor: cursor, shape: shape, changed: changed)
    }

    private static func glyph(_ code: UInt32, _ texts: [String]) -> String? {
        if code == 0 { return "" }
        if code < 0x80000000 { return Unicode.Scalar(code).map(String.init) }
        let index = Int(code - 0x80000000)
        return index < texts.count ? texts[index] : nil
    }
}
