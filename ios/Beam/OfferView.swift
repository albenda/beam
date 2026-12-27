import SwiftUI

/// Someone wants to send something here.
struct OfferView: View {
    @Environment(Engine.self) private var engine
    let offer: Offer
    @State private var trust = false

    var body: some View {
        VStack(spacing: 18) {
            VStack(spacing: 12) {
                DeviceArt(kind: offer.deviceKind, size: 92)
                Text("\(offer.senderName) wants to share \(offer.summary)")
                    .font(.title3.weight(.semibold))
                    .multilineTextAlignment(.center)
                    .lineLimit(3)
                if offer.totalBytes > 0 {
                    Text(verbatim: Words.size(offer.totalBytes)).font(.subheadline).foregroundStyle(.secondary)
                }
            }
            .padding(.top, 26)

            if let image = picture {
                Image(uiImage: image).resizable().scaledToFit().clipShape(.rect(cornerRadius: 14)).frame(maxHeight: 170)
            } else if offer.files.count > 1 || !offer.urls.isEmpty {
                ScrollView {
                    VStack(spacing: 8) {
                        ForEach(offer.urls, id: \.self) { Text(verbatim: $0).lineLimit(2).frame(maxWidth: .infinity, alignment: .leading) }
                        ForEach(Array(offer.files.enumerated()), id: \.offset) { _, file in
                            HStack {
                                Text(verbatim: file.name).lineLimit(1).truncationMode(.middle)
                                Spacer()
                                if let size = file.size { Text(verbatim: Words.size(size)).foregroundStyle(.secondary) }
                            }
                        }
                    }
                    .font(.footnote)
                    .padding(14)
                }
                .frame(maxHeight: 130)
                .background(.primary.opacity(0.05), in: .rect(cornerRadius: 16))
            }

            if let code = offer.code {
                VStack(spacing: 2) {
                    Text(verbatim: Words.code(code)).font(.system(size: 38, weight: .semibold)).monospacedDigit().environment(\.layoutDirection, .leftToRight)
                        .accessibilityIdentifier("code")
                    Text("Does the other screen show the same code?").font(.footnote).foregroundStyle(.secondary)
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical, 12)
                .background(Color.accentColor.opacity(0.1), in: .rect(cornerRadius: 18))
            }
            if offer.canTrust {
                Toggle("The codes match. Accept from now on without asking", isOn: $trust).font(.subheadline)
            }

            Spacer(minLength: 0)
            HStack(spacing: 12) {
                Button { engine.answer(offer, accept: false) } label: { Text("Decline").frame(maxWidth: .infinity, minHeight: 34) }
                    .buttonStyle(.bordered)
                    .accessibilityIdentifier("decline")
                Button { engine.answer(offer, accept: true, trust: trust) } label: { Text("Accept").frame(maxWidth: .infinity, minHeight: 34) }
                    .buttonStyle(.borderedProminent)
                    .accessibilityIdentifier("accept")
            }
            .fontWeight(.semibold)
            .buttonBorderShape(.capsule)
            .controlSize(.large)
        }
        .padding(.horizontal, 24)
        .padding(.bottom, 14)
        .presentationDetents([picture == nil && offer.files.count < 2 ? .fraction(0.68) : .large])
        .presentationCornerRadius(30)
        .presentationBackground(Color.canvas)
    }

    private var picture: UIImage? {
        guard let text = offer.thumbnail, let comma = text.firstIndex(of: ","),
              let data = Data(base64Encoded: String(text[text.index(after: comma)...])) else { return nil }
        return UIImage(data: data)
    }
}
