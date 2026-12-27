import Photos
import SwiftUI
import UniformTypeIdentifiers

/// Photos and videos that arrive go to the Photos app; everything else stays in the Files app.
enum Library {
    static let setting = "savesToPhotos"

    static func keep(_ paths: [String]) async {
        guard UserDefaults.standard.object(forKey: setting) as? Bool ?? true else { return }
        let media = paths.map(URL.init(fileURLWithPath:)).compactMap { url -> (URL, PHAssetResourceType)? in
            guard let type = UTType(filenameExtension: url.pathExtension) else { return nil }
            if type.conforms(to: .image) { return (url, .photo) }
            if type.conforms(to: .movie) { return (url, .video) }
            return nil
        }
        guard !media.isEmpty, await PHPhotoLibrary.requestAuthorization(for: .addOnly) == .authorized else { return }
        for (url, type) in media {
            // Moving it keeps a long video from taking its place twice. If Photos doesn't
            // want the file, it stays where it is.
            try? await PHPhotoLibrary.shared().performChanges {
                let options = PHAssetResourceCreationOptions()
                options.shouldMoveFile = true
                PHAssetCreationRequest.forAsset().addResource(with: type, fileURL: url, options: options)
            }
        }
    }
}

/// A photo or video from the picker, as the file it is.
struct Picked: Transferable {
    let url: URL

    static var transferRepresentation: some TransferRepresentation {
        FileRepresentation(importedContentType: .movie) { try Picked($0) }
        FileRepresentation(importedContentType: .image) { try Picked($0) }
    }

    init(_ file: ReceivedTransferredFile) throws {
        url = Engine.waiting.appendingPathComponent(file.file.lastPathComponent)
        try FileManager.default.copyItem(at: file.file, to: url)
    }
}
