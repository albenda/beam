import SwiftUI

enum Words {
    static func error(_ code: String?) -> String {
        switch code {
        case "peer_gone": String(localized: "That device is no longer in range")
        case "prompt_gone": String(localized: "This request was already answered or has expired")
        case "bad_link": String(localized: "Only web links can be sent")
        case "nothing_to_send": String(localized: "Nothing to send")
        case "too_many_files": String(localized: "Too many files in one go")
        case "withdrawn": String(localized: "The sender gave up")
        case "stalled": String(localized: "The connection stopped responding")
        case "unreachable": String(localized: "Could not reach that device. Check its firewall")
        case "interrupted": String(localized: "The connection was cut")
        case "disk_full": String(localized: "There is no room left")
        case "not_confirmed": String(localized: "The codes were not compared in time. Nothing was sent")
        case "wrong_device": String(localized: "Another device answered in its place. Nothing was sent")
        case "file_changed": String(localized: "The file changed while it was being sent")
        case "transfer_gone": String(localized: "That transfer already ended")
        default: String(localized: "It did not work. Try again")
        }
    }

    static func size(_ bytes: Int64) -> String {
        bytes.formatted(.byteCount(style: .file))
    }

    static func code(_ code: String) -> String {
        // Isolated left to right, or a Hebrew screen swaps the two halves.
        "\u{2066}\(code.prefix(3)) \(code.dropFirst(3))\u{2069}"
    }

    static func status(_ t: Transfer) -> LocalizedStringKey {
        switch t.status {
        case "asking": t.incoming ? "Incoming…" : "Waiting…"
        case "completed": t.incoming ? "Received" : "Sent"
        case "declined": "Declined"
        case "cancelled": "Cancelled"
        case "failed": "Failed"
        default: "\(Int(t.fraction * 100))%"
        }
    }
}

extension Color {
    static let canvas = Color("Canvas")
    static let platter = Color("Platter")
    static let good = Color("Good")
}

/// A picture of a device.
struct DeviceArt: View {
    let kind: String
    var size: CGFloat = 92

    var body: some View {
        Image(["iphone", "ipad", "mac", "macbook"].contains(kind) ? kind : "desktop")
            .resizable()
            .scaledToFit()
            .frame(width: size, height: size)
            .accessibilityHidden(true)
    }
}

/// Light that passes over a card while Beam waits for something.
struct Sweep: View {
    @State private var over = false
    @Environment(\.accessibilityReduceMotion) private var still

    var body: some View {
        GeometryReader { space in
            if !still {
                LinearGradient(colors: [.clear, .accentColor.opacity(0.16), .clear], startPoint: .leading, endPoint: .trailing)
                    .frame(width: space.size.width * 0.6)
                    .offset(x: over ? space.size.width : -space.size.width * 0.6)
                    .animation(.easeInOut(duration: 1.9).repeatForever(autoreverses: false), value: over)
                    .onAppear { over = true }
            }
        }
        .accessibilityHidden(true)
        .allowsHitTesting(false)
    }
}

/// The devices nearby, a wide card for each. The card fills up as the files go over.
struct Nearby: View {
    @Environment(Engine.self) private var engine
    @Environment(\.horizontalSizeClass) private var width
    let choose: (Device) -> Void

    /// Where there is room, on an iPad, the picture is large and stands above the name.
    private var roomy: Bool { width == .regular }

    var body: some View {
        LazyVGrid(columns: [GridItem(.adaptive(minimum: 300), spacing: 12)], spacing: 12) {
            ForEach(engine.peers) { card($0) }
        }
        .animation(.spring(duration: 0.45), value: engine.peers)
    }

    private func card(_ device: Device) -> some View {
        let transfer = engine.transfers.first { $0.peerId == device.id }
        return Button { choose(device) } label: {
            let layout = roomy ? AnyLayout(VStackLayout(alignment: .leading, spacing: 0)) : AnyLayout(HStackLayout(spacing: 16))
            layout {
                DeviceArt(kind: device.deviceKind, size: roomy ? 190 : 76)
                    .frame(maxWidth: roomy ? .infinity : nil)
                    .padding(.top, roomy ? 14 : 0)
                HStack(spacing: 16) {
                    VStack(alignment: .leading, spacing: 3) {
                        HStack(spacing: 6) {
                            Text(verbatim: device.name).font(.headline).lineLimit(2).multilineTextAlignment(.leading)
                            if device.trusted {
                                Image(systemName: "checkmark.shield.fill").font(.footnote).foregroundStyle(Color.accentColor)
                            }
                        }
                        if let transfer {
                            Text(Words.status(transfer))
                                .monospacedDigit()
                                .foregroundStyle(transfer.status == "completed" ? Color.good : ["failed", "declined"].contains(transfer.status) ? .red : .accentColor)
                        } else {
                            Text("Tap to send").foregroundStyle(.secondary)
                        }
                    }
                    .font(.subheadline)
                    Spacer(minLength: 0)
                    Image(systemName: transfer?.status == "completed" ? "checkmark" : "arrow.up")
                        .font(.system(size: 15, weight: .bold))
                        .foregroundStyle(transfer?.status == "completed" ? Color.good : .accentColor)
                        .opacity(transfer?.isRunning == true ? 0 : 1)
                }
                .padding(.bottom, roomy ? 20 : 0)
            }
            .padding(.horizontal, 18)
            .frame(maxWidth: .infinity, minHeight: 108)
            .background { fill(transfer) }
            .background(Color.platter)
            .clipShape(.rect(cornerRadius: 24))
            .overlay(RoundedRectangle(cornerRadius: 24).strokeBorder(.primary.opacity(0.07)))
            .contentShape(.rect(cornerRadius: 24))
        }
        .buttonStyle(Press())
        .contextMenu {
            Button(device.trusted ? "Stop trusting" : "Trust: accept files without asking",
                   systemImage: device.trusted ? "shield.slash" : "checkmark.shield") {
                engine.trust(device, !device.trusted)
            }
        }
        .accessibilityIdentifier("device-\(device.name)")
        .transition(.move(edge: .bottom).combined(with: .opacity))
    }

    @ViewBuilder private func fill(_ transfer: Transfer?) -> some View {
        if transfer?.status == "asking" {
            Sweep()
        } else if let transfer, transfer.isRunning || transfer.status == "completed" {
            GeometryReader { space in
                (transfer.status == "completed" ? Color.good : .accentColor).opacity(0.14)
                    .frame(width: space.size.width * transfer.fraction)
                    .animation(.linear(duration: 0.15), value: transfer.fraction)
            }
        }
    }
}

struct Press: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(configuration.isPressed ? 0.95 : 1)
            .animation(.spring(duration: 0.25), value: configuration.isPressed)
    }
}

/// The transfer that is going on now, or just ended.
struct TransferCard: View {
    @Environment(Engine.self) private var engine
    let transfer: Transfer
    var open: ((Transfer) -> Void)?

    var body: some View {
        VStack(spacing: 10) {
            HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: transfer.status == "transferring" ? transfer.currentFile : transfer.summary)
                        .font(.subheadline.weight(.semibold))
                        .lineLimit(1)
                        .truncationMode(.middle)
                    detail.font(.caption).foregroundStyle(.secondary).monospacedDigit().lineLimit(2)
                }
                Spacer(minLength: 0)
                if transfer.isRunning {
                    Button("Cancel") { engine.cancel(transfer) }.buttonStyle(.bordered).buttonBorderShape(.capsule).controlSize(.small)
                } else if transfer.status == "completed", transfer.incoming, let open {
                    Button("Open") { open(transfer) }.buttonStyle(.borderedProminent).buttonBorderShape(.capsule).controlSize(.small)
                }
            }
            if let code = transfer.code, transfer.incoming ? transfer.status == "transferring" : transfer.status == "asking" {
                HStack {
                    Text("Same code on the other screen?").font(.footnote)
                    Spacer()
                    Text(verbatim: Words.code(code)).font(.title2.weight(.semibold)).monospacedDigit().environment(\.layoutDirection, .leftToRight)
                }
                .padding(.top, 2)
                if transfer.needsConfirm {
                    Button { engine.confirm(transfer) } label: { Text("Yes, send").frame(maxWidth: .infinity) }
                        .buttonStyle(.borderedProminent).buttonBorderShape(.capsule)
                        .accessibilityIdentifier("confirm")
                }
            } else {
                ProgressView(value: transfer.fraction).tint(transfer.status == "completed" ? Color.good : .accentColor)
            }
        }
        .padding(16)
        .background(Color.platter, in: .rect(cornerRadius: 22))
        .shadow(color: .black.opacity(0.14), radius: 20, y: 8)
        .accessibilityIdentifier("transfer-\(transfer.status)")
    }

    private var detail: Text {
        let who = transfer.incoming ? Text("From \(transfer.peerName)") : Text("To \(transfer.peerName)")
        switch transfer.status {
        case "transferring":
            return Text(verbatim: "\(Words.size(transfer.bytesDone)) / \(Words.size(transfer.bytesTotal))"
                + (transfer.speedBps > 0 ? " · \(Words.size(transfer.speedBps))/s" : ""))
        case "failed": return Text(verbatim: Words.error(transfer.error))
        case "declined": return Text("\(who) · \(Text("Declined"))")
        case "cancelled": return Text("\(who) · \(Text("Cancelled"))")
        default: return who
        }
    }
}
