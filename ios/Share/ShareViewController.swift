import SwiftUI
import UniformTypeIdentifiers

/// Beam in the share sheet of other apps.
final class ShareViewController: UIViewController {
    override func viewDidLoad() {
        super.viewDidLoad()
        Engine.emptyWaiting()
        Engine.shared.start(inExtension: true)
        Engine.shared.resume()
        let host = UIHostingController(rootView: ShareView(close: { [weak self] in self?.close() }).environment(Engine.shared))
        addChild(host)
        host.view.frame = view.bounds
        host.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.addSubview(host.view)
        host.didMove(toParent: self)
        Task { await collect() }
    }

    private func close() {
        Engine.shared.pause()
        extensionContext?.completeRequest(returningItems: nil)
    }

    private func collect() async {
        let items = (extensionContext?.inputItems as? [NSExtensionItem] ?? []).flatMap { $0.attachments ?? [] }
        var files: [URL] = []
        var links: [String] = []
        for item in items {
            if item.hasItemConformingToTypeIdentifier(UTType.url.identifier), !item.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier) {
                if let url = try? await item.loadItem(forTypeIdentifier: UTType.url.identifier) as? URL { links.append(url.absoluteString) }
            } else if let file = await copy(item) {
                files.append(file)
            }
        }
        // A page shared together with a picture of it is about the page.
        Engine.shared.outboxLinks = links
        Engine.shared.outbox = links.isEmpty ? files : []
        if files.isEmpty && links.isEmpty { Engine.shared.notice = String(localized: "Some items could not be read") }
    }

    private func copy(_ item: NSItemProvider) async -> URL? {
        guard let type = item.registeredTypeIdentifiers.first(where: { UTType($0)?.conforms(to: .data) ?? false }) ?? item.registeredTypeIdentifiers.first else { return nil }
        return await withCheckedContinuation { done in
            item.loadFileRepresentation(forTypeIdentifier: type) { url, _ in
                // The system's copy goes away when this block ends.
                let copy = url.flatMap { url -> URL? in
                    let to = Engine.waiting.appendingPathComponent(url.lastPathComponent)
                    return (try? FileManager.default.copyItem(at: url, to: to)).map { to }
                }
                done.resume(returning: copy)
            }
        }
    }
}

struct ShareView: View {
    @Environment(Engine.self) private var engine
    let close: () -> Void
    @State private var sent = false

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                Spacer(minLength: 0)
                if engine.networkDenied {
                    Text("Allow Local Network for Beam in the phone's settings.").foregroundStyle(.secondary).multilineTextAlignment(.center)
                } else if engine.peers.isEmpty {
                    ProgressView().padding(.bottom, 10)
                    Text("Looking for devices").font(.title3.weight(.semibold))
                    Text("Open Beam on a computer on the same Wi-Fi and it shows up here.").font(.subheadline).foregroundStyle(.secondary).multilineTextAlignment(.center)
                } else {
                    Nearby { device in
                        guard engine.hasOutbox else { return }
                        sent = true
                        engine.send(to: device)
                    }
                }
                Spacer(minLength: 0)
                if let now = engine.transfers.first { TransferCard(transfer: now) }
            }
            .padding(20)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Color.canvas)
            .navigationTitle(Text(verbatim: "Beam"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button(engine.transfers.first?.isRunning == true ? "Cancel" : "Done") {
                        engine.transfers.filter(\.isRunning).forEach(engine.cancel)
                        close()
                    }
                }
            }
        }
        .interactiveDismissDisabled(engine.transfers.contains(where: \.isRunning))
        .onChange(of: engine.transfers.first?.status) { _, now in
            guard sent, now == "completed" else { return }
            Task {
                try? await Task.sleep(for: .seconds(1.2))
                close()
            }
        }
    }
}
