import SwiftUI

struct SettingsView: View {
    @Environment(Engine.self) private var engine
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openURL) private var openURL
    @AppStorage(Library.setting) private var savesToPhotos = true
    @State private var name = ""

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("Name", text: $name).submitLabel(.done).onSubmit(rename)
                } header: { Text("Name") } footer: { Text("Other devices see this name.") }

                Section {
                    Picker("Files that arrive", selection: Binding(get: { engine.me?.autoAccept ?? "ask" }, set: engine.set(autoAccept:))) {
                        Text("Always ask").tag("ask")
                        Text("Trusted devices don't ask").tag("trusted")
                        Text("Accept all").tag("always")
                    }
                    Toggle("Save photos and videos to Photos", isOn: $savesToPhotos)
                } footer: { Text("Other files are in the Files app, in the Beam folder.") }

                Section {
                    link("Language", "globe", UIApplication.openSettingsURLString)
                    link("Beam for computers", "desktopcomputer", "https://github.com/albenda/beam")
                    link("Help", "questionmark.circle", "https://albenda.github.io/beam/\(hebrew)support/")
                    link("Privacy", "hand.raised", "https://albenda.github.io/beam/\(hebrew)privacy/")
                } footer: {
                    Text("Beam sends straight from device to device over your own network, encrypted, with no account and no cloud. Receiving works while Beam is open.")
                }
            }
            .navigationTitle("Settings")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .topBarTrailing) { Button("Done") { rename(); dismiss() }.accessibilityIdentifier("done") } }
        }
        .onAppear { name = engine.me?.name ?? "" }
    }

    /// The Hebrew pages have the same names, in a folder of their own.
    private var hebrew: String { Bundle.main.preferredLocalizations.first == "he" ? "he/" : "" }

    private func link(_ title: LocalizedStringKey, _ symbol: String, _ address: String) -> some View {
        Button { if let url = URL(string: address) { openURL(url) } } label: { Label(title, systemImage: symbol) }.foregroundStyle(.primary)
    }

    private func rename() {
        let new = name.trimmingCharacters(in: .whitespaces)
        if !new.isEmpty, new != engine.me?.name { engine.rename(new) }
    }
}
