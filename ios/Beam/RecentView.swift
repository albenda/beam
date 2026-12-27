import SwiftUI

struct RecentView: View {
    @Environment(Engine.self) private var engine
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openURL) private var openURL
    let open: (URL) -> Void

    var body: some View {
        NavigationStack {
            Group {
                if engine.history.isEmpty {
                    ContentUnavailableView("Nothing here yet", systemImage: "clock", description: Text("What you send and receive shows up here."))
                } else {
                    List(engine.history) { item in
                        Button { show(item) } label: { row(item) }.foregroundStyle(.primary)
                    }
                }
            }
            .navigationTitle("Recent")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                if !engine.history.isEmpty {
                    ToolbarItem(placement: .topBarLeading) { Button("Clear") { engine.clearHistory() } }
                }
                ToolbarItem(placement: .topBarTrailing) { Button("Done") { dismiss() }.accessibilityIdentifier("done") }
            }
        }
    }

    private func row(_ item: PastTransfer) -> some View {
        HStack(spacing: 12) {
            DeviceArt(kind: item.deviceKind, size: 44)
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: item.summary).font(.subheadline.weight(.semibold)).lineLimit(1).truncationMode(.middle)
                (item.direction == "receive" ? Text("From \(item.peerName)") : Text("To \(item.peerName)"))
                    .font(.caption).foregroundStyle(.secondary)
            }
            Spacer()
            Text(Date(timeIntervalSince1970: item.timestampMs / 1000), format: .relative(presentation: .named))
                .font(.caption).foregroundStyle(.secondary)
        }
    }

    private func show(_ item: PastTransfer) {
        if let text = item.urls.first, let url = URL(string: text) {
            openURL(url)
        } else if let path = item.paths.first, FileManager.default.fileExists(atPath: path) {
            dismiss()
            open(URL(fileURLWithPath: path))
        } else if item.direction == "receive", let photos = URL(string: "photos-redirect://") {
            openURL(photos)
        }
    }
}
