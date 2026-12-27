import PhotosUI
import QuickLook
import SwiftUI

struct HomeView: View {
    /// On an iPad everything keeps to one column in the middle.
    private static let column: CGFloat = 720

    @Environment(Engine.self) private var engine
    @Environment(\.openURL) private var openURL

    @State private var sheet: Sheet?
    @State private var target: Device?
    @State private var choosing = false
    @State private var photos: [PhotosPickerItem] = []
    @State private var pickingPhotos = false
    @State private var pickingFiles = false
    @State private var typingLink = false
    @State private var link = ""
    @State private var preparing = false
    @State private var preview: URL?

    enum Sheet: String, Identifiable {
        case settings, recent
        var id: String { rawValue }
    }

    // In steps, because the compiler gives up on one long chain.
    var body: some View {
        asking
            .alert("Send a link", isPresented: $typingLink) {
                TextField(text: $link) { Text(verbatim: "https://") }.keyboardType(.URL).textInputAutocapitalization(.never).autocorrectionDisabled()
                Button("Cancel", role: .cancel) { link = "" }
                Button("Send", action: takeLink)
            }
            .alert(Text(verbatim: engine.notice ?? ""), isPresented: noticeShown) {
                Button("OK") {}
            }
            .quickLookPreview($preview)
            .sensoryFeedback(.success, trigger: engine.transfers.filter { $0.status == "completed" }.count) { $1 > $0 }
            .sensoryFeedback(.impact, trigger: engine.incoming.count) { $1 > $0 }
    }

    private var screen: some View {
        NavigationStack {
            ZStack(alignment: .bottom) {
                Color.canvas.ignoresSafeArea()
                VStack(spacing: 0) {
                    me
                    banner
                    middle
                    if let now = engine.transfers.first(where: { t in !engine.incoming.contains { $0.id == t.id } }) {
                        TransferCard(transfer: now, open: open)
                            .padding(.horizontal, 18)
                            .padding(.bottom, 14)
                            .frame(maxWidth: Self.column)
                            .transition(.move(edge: .bottom).combined(with: .opacity))
                    }
                    actions
                }
                .animation(.spring(duration: 0.4), value: engine.transfers.map(\.id))
            }
            .navigationTitle(Text(verbatim: "Beam"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    Button("Recent", systemImage: "clock") { sheet = .recent }.accessibilityIdentifier("recent")
                }
                ToolbarItem(placement: .topBarTrailing) {
                    Button("Settings", systemImage: "slider.horizontal.3") { sheet = .settings }.accessibilityIdentifier("settings")
                }
            }
        }
    }

    private var asking: some View {
        screen
            .sheet(item: $sheet) { which in
                Group {
                    switch which {
                    case .settings: SettingsView()
                    case .recent: RecentView(open: { preview = $0 })
                    }
                }
                .sheet(item: offer(when: true)) { OfferView(offer: $0) }
            }
            .sheet(item: offer(when: !covered)) { OfferView(offer: $0) }
            .confirmationDialog(target.map { Text("Send to \($0.name)") } ?? Text(verbatim: ""), isPresented: $choosing, titleVisibility: .visible) {
                Button("Photos") { pickingPhotos = true }
                Button("Files") { pickingFiles = true }
                Button("Link") { typingLink = true }
            }
            .photosPicker(isPresented: $pickingPhotos, selection: $photos, preferredItemEncoding: .current)
            .onChange(of: photos) { _, items in Task { await take(items) } }
            .fileImporter(isPresented: $pickingFiles, allowedContentTypes: [.item, .folder], allowsMultipleSelection: true) { take($0) }
    }

    private var noticeShown: Binding<Bool> {
        Binding(get: { engine.notice != nil }, set: { if !$0 { engine.notice = nil } })
    }

    /// Something is open over the main screen, and iOS shows only one thing at a time over each screen.
    private var covered: Bool {
        sheet != nil || choosing || pickingPhotos || pickingFiles || typingLink || preview != nil || engine.notice != nil
    }

    /// A request shows over Settings and Recent at once, and waits for a picker or a question to close.
    private func offer(when free: Bool) -> Binding<Offer?> {
        // Swiping the sheet away is an answer too: no.
        Binding(get: { free ? engine.incoming.first : nil }, set: { if free, $0 == nil, let o = engine.incoming.first { engine.answer(o, accept: false) } })
    }

    @ViewBuilder private var banner: some View {
        if engine.hasOutbox || preparing {
            HStack(spacing: 10) {
                if preparing {
                    ProgressView().tint(.white)
                    Text("Preparing…")
                } else {
                    Text("\(max(engine.outbox.count, engine.outboxLinks.count)) items ready. Tap a device")
                    Button("Cancel") { engine.outbox = []; engine.outboxLinks = [] }
                        .font(.footnote.weight(.semibold))
                        .padding(.horizontal, 11).padding(.vertical, 5)
                        .background(.white.opacity(0.2), in: .capsule)
                }
            }
            .font(.subheadline.weight(.medium))
            .foregroundStyle(.white)
            .padding(.leading, 17).padding(.trailing, 8).padding(.vertical, 8)
            .background(Color.accentColor, in: .capsule)
            .padding(.top, 10)
        }
    }

    private var middle: some View {
        GeometryReader { space in
            ScrollView {
                VStack(spacing: 0) {
                    if engine.networkDenied {
                        note("Beam can't see your network", "Allow Local Network for Beam in the phone's settings.") {
                            if let url = URL(string: UIApplication.openSettingsURLString) { openURL(url) }
                        } label: { Text("Open Settings") }
                    } else if engine.peers.isEmpty {
                        RoundedRectangle(cornerRadius: 24)
                            .fill(Color.platter)
                            .overlay { if engine.me?.mode != "Off" { Sweep() } }
                            .clipShape(.rect(cornerRadius: 24))
                            .overlay(RoundedRectangle(cornerRadius: 24).strokeBorder(.primary.opacity(0.07)))
                            .frame(height: 108)
                            .padding(.horizontal, 18)
                            .padding(.bottom, 24)
                            .frame(maxWidth: Self.column)
                        note("Looking for devices", "Open Beam on a computer on the same Wi-Fi and it shows up here.") {
                            engine.lookAgain()
                        } label: { Text("Look again") }
                    } else {
                        VStack(alignment: .leading, spacing: 12) {
                            Text("Nearby").font(.title2.weight(.bold)).padding(.horizontal, 4).accessibilityAddTraits(.isHeader)
                            Nearby(choose: choose)
                        }
                        .padding(.horizontal, 18)
                        .padding(.vertical, 20)
                        .frame(maxWidth: Self.column, maxHeight: .infinity, alignment: .top)
                    }
                }
                .frame(maxWidth: .infinity, minHeight: space.size.height)
            }
            .scrollBounceBehavior(.basedOnSize)
            .scrollIndicators(.hidden)
        }
    }

    private func note(_ title: LocalizedStringKey, _ text: LocalizedStringKey, action: @escaping () -> Void, label: () -> Text) -> some View {
        VStack(spacing: 8) {
            Text(title).font(.title2.weight(.semibold))
            Text(text).font(.subheadline).foregroundStyle(.secondary).multilineTextAlignment(.center)
            Button(action: action, label: label).buttonStyle(.bordered).buttonBorderShape(.capsule).padding(.top, 8)
        }
        .frame(maxWidth: 300)
    }

    /// This phone, and who can see it.
    private var me: some View {
        Menu {
            Picker("Visible to", selection: Binding(get: { engine.me?.mode ?? "Everyone" }, set: engine.set(mode:))) {
                Text("Everyone").tag("Everyone")
                Text("Trusted only").tag("Contacts")
                Text("No one").tag("Off")
            }
        } label: {
            HStack(spacing: 10) {
                DeviceArt(kind: engine.me?.kind ?? "iphone", size: 38)
                VStack(alignment: .leading, spacing: 1) {
                    Text(verbatim: engine.me?.name ?? "").font(.subheadline.weight(.semibold)).foregroundStyle(Color.primary).lineLimit(1)
                    Group {
                        switch engine.me?.mode {
                        case "Off": Text("Not visible")
                        case "Contacts": Text("Visible to trusted only")
                        default: Text("Visible to everyone")
                        }
                    }
                    .font(.footnote)
                    .foregroundStyle(Color.secondary)
                }
                Spacer(minLength: 0)
                Image(systemName: "chevron.up.chevron.down").font(.footnote.weight(.semibold)).foregroundStyle(Color.secondary)
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 9)
            .background(Color.primary.opacity(0.05), in: .rect(cornerRadius: 18))
        }
        .accessibilityIdentifier("visibility")
        .padding(.horizontal, 18)
        .padding(.top, 8)
        .frame(maxWidth: Self.column)
    }

    private var actions: some View {
        HStack(spacing: 10) {
            action("Photos", "photo.on.rectangle") { target = nil; pickingPhotos = true }
            action("Files", "folder") { target = nil; pickingFiles = true }
            action("Link", "link") { target = nil; typingLink = true }
        }
        .padding(.horizontal, 18)
        .padding(.bottom, 10)
        .frame(maxWidth: Self.column)
    }

    private func action(_ title: LocalizedStringKey, _ symbol: String, _ act: @escaping () -> Void) -> some View {
        Button(action: act) {
            Label(title, systemImage: symbol)
                .font(.subheadline.weight(.semibold))
                .frame(maxWidth: .infinity, minHeight: 48)
                .background(Color.platter, in: .capsule)
                .overlay(Capsule().strokeBorder(.primary.opacity(0.07)))
        }
        .buttonStyle(Press())
        .foregroundStyle(.primary)
        .accessibilityIdentifier(symbol)
    }

    // MARK: Sending

    private func choose(_ device: Device) {
        if engine.hasOutbox {
            engine.send(to: device)
        } else {
            target = device
            choosing = true
        }
    }

    private func ready(_ files: [URL], links: [String] = []) {
        guard !files.isEmpty || !links.isEmpty else { return }
        engine.outbox = files
        engine.outboxLinks = links
        // Straight to the device that was tapped, or to the only one there is.
        if let to = target ?? (engine.peers.count == 1 ? engine.peers.first : nil) { engine.send(to: to) }
        target = nil
    }

    private func take(_ items: [PhotosPickerItem]) async {
        guard !items.isEmpty else { return }
        photos = []
        preparing = true
        var files: [URL] = []
        for item in items {
            if let picked = try? await item.loadTransferable(type: Picked.self) { files.append(picked.url) }
        }
        preparing = false
        if files.count < items.count { engine.notice = String(localized: "Some items could not be read") }
        ready(files)
    }

    private func take(_ result: Result<[URL], Error>) {
        guard case .success(let urls) = result else { return }
        preparing = true
        Task {
            let files = await Task.detached { () -> [URL] in
                urls.compactMap { url in
                    let open = url.startAccessingSecurityScopedResource()
                    defer { if open { url.stopAccessingSecurityScopedResource() } }
                    let copy = Engine.waiting.appendingPathComponent(url.lastPathComponent)
                    // On the phone's own disk this is a clone: instant, and takes no room.
                    return (try? FileManager.default.copyItem(at: url, to: copy)).map { copy }
                }
            }.value
            preparing = false
            ready(files)
        }
    }

    private func takeLink() {
        let text = link.trimmingCharacters(in: .whitespacesAndNewlines)
        link = ""
        guard !text.isEmpty else { return }
        ready([], links: [text.contains("://") ? text : "https://\(text)"])
    }

    private func open(_ transfer: Transfer) {
        if let text = transfer.urls.first, let url = URL(string: text) {
            openURL(url)
        } else if let path = transfer.savedPaths.first {
            let url = URL(fileURLWithPath: path)
            if FileManager.default.fileExists(atPath: path) {
                preview = url
            } else if let photos = URL(string: "photos-redirect://") {
                openURL(photos)
            }
        }
    }
}
