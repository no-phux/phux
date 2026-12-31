import AVFoundation
import Foundation
import UniformTypeIdentifiers

/// What became of one picked file: a copy that only this app can read, or why there is none.
enum PickedCopy: Sendable, Equatable {
    case there(String)
    case unread
    /// It has so many bytes.
    case tooLarge(Int)

    static func kind(of provider: NSItemProvider) -> UTType? {
        let types = provider.registeredTypeIdentifiers.compactMap { UTType($0) }
        // One that agents can read, before the camera's own.
        return types.first { [.png, .jpeg, .gif, .webP].contains($0) }
            ?? types.first { $0.conforms(to: .image) } ?? types.first { $0.conforms(to: .movie) }
    }

    /// `shrinks` is called when that takes a while longer.
    @MainActor
    static func load(_ provider: NSItemProvider, shrinks: @escaping @MainActor @Sendable () -> Void) async -> PickedCopy {
        guard let type = kind(of: provider) else { return .unread }
        let own: URL? = await withCheckedContinuation { continuation in
            _ = provider.loadFileRepresentation(forTypeIdentifier: type.identifier) { @Sendable url, why in
                if let why { NSLog("Phux: a picked file could not be read: %@", String(describing: why)) }
                continuation.resume(returning: url.flatMap(take))
            }
        }
        guard let own else { return .unread }
        defer { try? FileManager.default.removeItem(at: own) }
        return await keep(own, shrinks: shrinks)
    }

    /// The system's file lives only for the callback that names it. A copy on the same disk costs nothing.
    private static func take(_ url: URL) -> URL? {
        let own = FileManager.default.temporaryDirectory
            .appending(path: "picked-\(UUID().uuidString).\(url.pathExtension)")
        do { try FileManager.default.copyItem(at: url, to: own) } catch { return nil }
        return own
    }

    /// Read without loading what the cap would refuse.
    static func keep(_ url: URL, most: Int = Attachments.maximumBytes,
                     shrinks: @MainActor @Sendable () -> Void) async -> PickedCopy {
        guard let size = bytes(in: url) else { return .unread }
        var from = url
        if size > most {
            guard UTType(filenameExtension: url.pathExtension)?.conforms(to: .movie) == true else { return .tooLarge(size) }
            await shrinks()
            guard let small = await smaller(url, than: most) else { return .tooLarge(size) }
            from = small
        }
        defer { if from != url { try? FileManager.default.removeItem(at: from) } }
        guard let data = try? Data(contentsOf: from, options: .mappedIfSafe),
              let file = Attachments.file(data, named: from.lastPathComponent),
              let path = Attachments.kept(file) else { return .unread }
        return .there(path)
    }

    private static func bytes(in url: URL) -> Int? { try? url.resourceValues(forKeys: [.fileSizeKey]).fileSize }

    /// The best picture that fits, as H.264, which agents can read.
    private static func smaller(_ url: URL, than most: Int) async -> URL? {
        let asset = AVURLAsset(url: url)
        for preset in [AVAssetExportPreset1280x720, AVAssetExportPreset960x540, AVAssetExportPreset640x480] {
            guard let export = AVAssetExportSession(asset: asset, presetName: preset) else { continue }
            export.outputFileType = .mp4
            if let guess = try? await export.estimatedOutputFileLengthInBytes, guess > Int64(most) { continue }
            let to = FileManager.default.temporaryDirectory.appending(path: "smaller-\(UUID().uuidString).mp4")
            do { try await export.export(to: to, as: .mp4) } catch {
                NSLog("Phux: a video could not be made smaller: %@", String(describing: error))
            }
            if let size = bytes(in: to), size > 0, size <= most { return to }
            try? FileManager.default.removeItem(at: to)
        }
        return nil
    }
}
