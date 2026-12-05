
import Foundation

struct UTType: Equatable {
    let identifier: String
    static let png = Self(identifier: "png")
    static let jpeg = Self(identifier: "jpg")
    static let gif = Self(identifier: "gif")
    static let webP = Self(identifier: "webp")
    static let svg = Self(identifier: "svg")
    static let image = Self(identifier: "image")
    init(identifier: String) { self.identifier = identifier }
    init?(filenameExtension: String) { self.identifier = filenameExtension }
    func conforms(to other: Self) -> Bool {
        self == other || (other == .image && [.png, .jpeg, .gif, .webP, .svg].contains(self))
    }
}
final class UIImage {
    let jpeg: Data
    init(jpeg: Data) { self.jpeg = jpeg }
    init?(data: Data) { return nil }
    func jpegData(compressionQuality: Double) -> Data? { jpeg }
}
@MainActor final class UIPasteboard {
    static let general = UIPasteboard()
    var hasImages = true
    var values: [String: Data] = [:]
    var image: UIImage?
    func data(forPasteboardType type: String) -> Data? { values[type] }
}
@MainActor enum Attachments {
