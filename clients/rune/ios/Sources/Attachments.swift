import AVFoundation
import PhotosUI
import UIKit
import UniformTypeIdentifiers

/// The system's menu and pickers for photos and files. They run out of process
/// and hand over only what was picked, so nothing here asks for the photo
/// library; only the camera asks. Blood owns where each file goes.
@MainActor
final class Attachments: NSObject {
    /// Under the server's 64 MiB, so a phone's copies of it stay bounded.
    nonisolated static let maximumBytes = 48 * 1024 * 1024
    nonisolated private static let maximumCount = 10

    /// One picked file, or nil when it could not be read.
    struct File: Sendable {
        let fileExtension: String
        let data: Data
    }
    /// The request, and copies of all that was picked in its order: nil for one that could not be read. Empty when
    /// the person left the picker. A menu that they put away says nothing.
    var picked: ((UInt32, [String?]) -> Void)?
    /// A picker covers the surface, or no longer does.
    var covering: ((Bool) -> Void)?
    private var request: UInt32 = 0

    /// Where the menu opens from.
    private let anchor = UIButton(type: .custom)

    /// Opens the menu from `source` in `host`.
    func show(request: UInt32, over host: UIView, at source: CGRect) {
        guard presenter(over: host) != nil else { return }
        self.request = request
        func item(_ title: String, _ symbol: String, _ run: @escaping (Attachments, UIViewController) -> Void) -> UIAction {
            UIAction(title: title, image: UIImage(systemName: symbol)) { [weak self, weak host] _ in
                if let self, let host, let presenter = self.presenter(over: host) { run(self, presenter) }
            }
        }
        var items = [
            item("Screenshots", "camera.viewfinder") { $0.photos(.any(of: [.screenshots, .screenRecordings]), from: $1) },
            item("Photo Library", "photo.on.rectangle") { $0.photos(.any(of: [.images, .videos]), from: $1) },
        ]
        if UIImagePickerController.isSourceTypeAvailable(.camera) {
            items.append(item("Take Photo", "camera") { $0.camera(from: $1) })
        }
        items.append(item("Choose File", "folder") { $0.files(from: $1) })
        anchor.menu = UIMenu(children: items)
        anchor.showsMenuAsPrimaryAction = true
        anchor.isAccessibilityElement = false
        anchor.frame = source
        // Under every control: it opens the menu and takes no touch itself.
        host.insertSubview(anchor, at: 0)
        anchor.performPrimaryAction()
    }

    private func presenter(over host: UIView) -> UIViewController? {
        guard let root = host.window?.rootViewController, root.presentedViewController == nil else { return nil }
        return root
    }

    private func photos(_ filter: PHPickerFilter, from presenter: UIViewController) {
        var configuration = PHPickerConfiguration()
        configuration.filter = filter
        configuration.selectionLimit = Self.maximumCount
        configuration.selection = .ordered
        // HEIC and HEVC arrive as JPEG and H.264, which agents can read.
        configuration.preferredAssetRepresentationMode = .compatible
        let picker = PHPickerViewController(configuration: configuration)
        picker.delegate = self
        present(picker, from: presenter)
    }

    private func camera(from presenter: UIViewController) {
        guard AVCaptureDevice.authorizationStatus(for: .video) != .denied else {
            let alert = UIAlertController(title: "Camera access is off",
                message: "Allow the camera in Settings to take a photo here.", preferredStyle: .alert)
            alert.addAction(UIAlertAction(title: "Cancel", style: .cancel))
            alert.addAction(UIAlertAction(title: "Open Settings", style: .default) { _ in
                if let url = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(url) }
            })
            return present(alert, from: presenter)
        }
        let picker = UIImagePickerController()
        picker.sourceType = .camera
        picker.delegate = self
        picker.modalPresentationStyle = .fullScreen
        present(picker, from: presenter)
    }

    private func files(from presenter: UIViewController) {
        // A copy: nothing here writes back, and a copy needs no scoped access.
        let picker = UIDocumentPickerViewController(forOpeningContentTypes: [.item], asCopy: true)
        picker.allowsMultipleSelection = true
        picker.delegate = self
        present(picker, from: presenter)
    }

    private func present(_ picker: UIViewController, from presenter: UIViewController) {
        covering?(true)
        presenter.present(picker, animated: true)
        // Each picker reports picks, cancels and swipes differently, and the
        // document picker dismisses itself: wait for what they all end in.
        // A cold one can take seconds to appear.
        Task { [weak self, weak picker] in
            let pause = Duration.milliseconds(100)
            for _ in 0..<100 where picker?.presentingViewController == nil { try? await Task.sleep(for: pause) }
            while picker?.presentingViewController != nil { try? await Task.sleep(for: pause) }
            self?.covering?(false)
        }
    }

    /// The pasteboard's image when it holds no text: a copied screenshot.
    /// Nil when the person declined, too; like text, that says nothing.
    static func pasted() -> File? {
        let board = UIPasteboard.general
        guard board.hasImages else { return nil }
        for type in [UTType.png, .jpeg] {
            if let data = board.data(forPasteboardType: type.identifier),
               let picked = file(data, named: type == .png ? "paste.png" : "paste.jpg") {
                return picked
            }
        }
        return board.image?.jpegData(compressionQuality: 0.85).flatMap { file($0, named: "paste.jpg") }
    }

    /// `data` as an agent can read it: PNG, JPEG, GIF, WebP and anything that
    /// isn't an image go byte for byte; other images (HEIC) become JPEG.
    nonisolated static func file(_ data: Data, named name: String) -> File? {
        guard !data.isEmpty, data.count <= maximumBytes else { return nil }
        let given = (name as NSString).pathExtension.lowercased()
        // What the server's upload folder accepts as an extension.
        let clean = (1...16).contains(given.utf8.count)
            && given.utf8.allSatisfy { (0x61...0x7a).contains($0) || (0x30...0x39).contains($0) }
        let type = clean ? UTType(filenameExtension: given) : nil
        let readable: [UTType] = [.png, .jpeg, .gif, .webP, .svg]
        if let type, type.conforms(to: .image), !readable.contains(where: type.conforms),
           let image = UIImage(data: data)?.jpegData(compressionQuality: 0.85), image.count <= maximumBytes {
            return File(fileExtension: "jpg", data: image)
        }
        return File(fileExtension: clean ? given : "bin", data: data)
    }

    /// A copy that only this app can read, and its path.
    nonisolated static func kept(_ file: File) -> String? {
        // The person reads this name while it is on its way.
        let image = UTType(filenameExtension: file.fileExtension)?.conforms(to: .image) == true
        let name = "\(image ? "photo" : "file")-\(UUID().uuidString.prefix(8).lowercased()).\(file.fileExtension)"
        let url = FileManager.default.temporaryDirectory.appending(path: name)
        do { try file.data.write(to: url, options: [.atomic, .completeFileProtection]) } catch { return nil }
        return url.path
    }

    /// Copied at once, so that only one of many is in memory. Read without loading what the cap would refuse.
    nonisolated static func copy(of url: URL) -> String? {
        guard let size = try? url.resourceValues(forKeys: [.fileSizeKey]).fileSize, size <= maximumBytes,
              let data = try? Data(contentsOf: url) else { return nil }
        return file(data, named: url.lastPathComponent).flatMap(kept)
    }

    /// A photo's temporary file lives only for the callback that names it.
    private static func load(_ provider: NSItemProvider) async -> String? {
        let types = provider.registeredTypeIdentifiers.compactMap { UTType($0) }
        let image = types.first { [.png, .jpeg, .gif, .webP].contains($0) } ?? types.first { $0.conforms(to: .image) }
        guard let type = image ?? types.first(where: { $0.conforms(to: .movie) }) else { return nil }
        return await withCheckedContinuation { continuation in
            _ = provider.loadFileRepresentation(forTypeIdentifier: type.identifier) { url, _ in
                continuation.resume(returning: url.flatMap(copy(of:)))
            }
        }
    }
}

extension Attachments: PHPickerViewControllerDelegate, UIDocumentPickerDelegate, UIImagePickerControllerDelegate,
    UINavigationControllerDelegate {
    func picker(_ picker: PHPickerViewController, didFinishPicking results: [PHPickerResult]) {
        let request = request
        picker.dismiss(animated: true)
        Task {
            var paths: [String?] = []
            for result in results { paths.append(await Self.load(result.itemProvider)) }
            picked?(request, paths)
        }
    }

    func documentPicker(_ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]) {
        let request = request
        Task {
            let paths = await Task.detached {
                let read = urls.prefix(Self.maximumCount).map { Self.copy(of: $0) }
                // The picker made these for this app alone.
                urls.forEach { try? FileManager.default.removeItem(at: $0) }
                return read
            }.value
            picked?(request, paths)
        }
    }
    func documentPickerWasCancelled(_ controller: UIDocumentPickerViewController) { picked?(request, []) }

    func imagePickerController(_ picker: UIImagePickerController,
                               didFinishPickingMediaWithInfo info: [UIImagePickerController.InfoKey: Any]) {
        let photo = (info[.originalImage] as? UIImage)?.jpegData(compressionQuality: 0.85)
        let request = request
        picker.dismiss(animated: true) { [weak self] in
            self?.picked?(request, [photo.flatMap { Self.file($0, named: "photo.jpg") }.flatMap(Self.kept)])
        }
    }
    func imagePickerControllerDidCancel(_ picker: UIImagePickerController) {
        picker.dismiss(animated: true)
        picked?(request, [])
    }
}
